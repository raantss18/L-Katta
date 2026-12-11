//! La liaison d'un appareil : identité, appareils liés, appairage, ouverture des canaux.

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Value, json};
use zeroize::{Zeroize, Zeroizing};

use crate::canal::Canal;
use crate::coffre::Identite;
use crate::echange::{
    NOISE, NOISE_APPAIRAGE, cle_de_session, condense, egaux, empreinte, engagement, etiquette, kem_initiateur, kem_repondeur, nom_propre,
    nouveau_code, pake, params, poignee, psk, secret_de_paire, verification,
};
use crate::erreur::{Erreur, err};
use crate::trames::{Echeance, Flux, POIGNEE, ecrire_trame, lire_trame};
use crate::types::{Appareil, Genre, PORT, adresse_complete, lire_qr};

const MODE_CANAL: u8 = b'C';
const MODE_APPAIRAGE: u8 = b'P';
/// Durée de validité d'une invitation.
pub const INVITATION: Duration = Duration::from_secs(5 * 60);
/// Temps laissé pour comparer et confirmer le code de vérification.
pub const CONFIRMATION: Duration = Duration::from_secs(120);
/// Taille de `journal.txt` au-delà de laquelle il passe en `journal.1.txt` (un seul ancien gardé).
pub(crate) const JOURNAL_MAX: u64 = 256 * 1024;

// --- État de l'appairage (montré par la bulle, l'app ou la ligne de commande) ------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Etat {
    Rien,
    /// Invitation ouverte : code à donner à l'autre appareil (et texte du code QR).
    Invitation { code: String, qr: String, expire: Instant },
    /// Connexion en cours avec l'autre appareil.
    Connexion,
    /// Comparer ce code avec celui de l'autre appareil, puis confirmer.
    Verifier { nom: String, code: String },
    /// En attente de la confirmation de l'autre appareil.
    AttenteAutre { nom: String },
    Lie { nom: String },
    Echec(Erreur),
}

struct Invitation {
    psk: [u8; 32],
    expire: Instant,
}

impl Drop for Invitation {
    fn drop(&mut self) {
        self.psk.zeroize();
    }
}

/// La liaison d'un appareil : identité, dossier des appareils liés, appairage en cours.
pub struct Liaison {
    dossier: PathBuf,
    prive: Zeroizing<Vec<u8>>,
    /// Clé aléatoire gardée par le `Coffre`, qui masque les secrets de paire écrits sur le disque.
    coffre: Zeroizing<[u8; 32]>,
    pub public: Vec<u8>,
    pub nom: String,
    /// Ce que cet appareil annonce à l'appairage.
    pub genre: Genre,
    /// Version de l'application, annoncée à l'appairage.
    version: String,
    invitation: Mutex<Option<Invitation>>,
    etat: Mutex<Etat>,
    decision: Mutex<Option<Sender<bool>>>,
    /// Adresse d'écoute (pour le texte du code QR).
    pub ecoute: Mutex<Vec<SocketAddr>>,
    /// Canaux ouverts (clé de l'autre appareil, signal de coupure) : retirer un appareil les ferme.
    canaux: Mutex<Vec<(Vec<u8>, Weak<AtomicBool>)>>,
}

/// Écrit un fichier privé (droits 600), par un fichier temporaire renommé.
pub fn ecrire_prive(chemin: &std::path::Path, contenu: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(d) = chemin.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Nom temporaire propre à cet appel ; créé neuf pour que les droits 600 s'appliquent toujours.
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nom = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = chemin.with_file_name(format!(".{nom}.{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_file(&tmp);
    {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        if let Err(e) = f.write_all(contenu) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    }
    std::fs::rename(tmp, chemin)
}

impl Liaison {
    /// Liaison avec une identité et un dossier donnés. `version` : celle de l'application.
    pub fn new(dossier: PathBuf, identite: Identite, nom: String, genre: Genre, version: &str) -> Arc<Liaison> {
        let Identite { prive, public, coffre } = identite;
        Arc::new(Liaison { dossier, prive, coffre, public, nom, genre, version: version.into(), invitation: Mutex::new(None), etat: Mutex::new(Etat::Rien), decision: Mutex::new(None), ecoute: Mutex::new(vec![]), canaux: Mutex::new(vec![]) })
    }

    pub(crate) fn fichier(&self) -> PathBuf {
        self.dossier.join("appareils.json")
    }

    /// Note un canal ouvert avec cet appareil ; rend son signal de coupure.
    fn suivre(&self, cle: &[u8]) -> Arc<AtomicBool> {
        let s = Arc::new(AtomicBool::new(false));
        let mut c = self.canaux.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|(_, w)| w.strong_count() > 0);
        c.push((cle.to_vec(), Arc::downgrade(&s)));
        s
    }

    pub fn appareils(&self) -> Vec<Appareil> {
        std::fs::read_to_string(self.fichier()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    /// Réécrit la liste des appareils liés (fichier privé).
    pub fn sauver(&self, l: &[Appareil]) -> Result<(), Erreur> {
        ecrire_prive(&self.fichier(), serde_json::to_string_pretty(l).map_err(err)?.as_bytes()).map_err(err)
    }

    /// Retire un appareil (par nom ou empreinte) : il est refusé aussitôt. Rend ce qu'il avait
    /// reçu (noms des clés et comptes copiés vers lui) : à changer s'il est perdu.
    pub fn retirer(&self, qui: &str) -> Result<Vec<String>, Erreur> {
        let mut l = self.appareils();
        let recus: Vec<String> = l.iter().filter(|a| a.nom == qui || a.empreinte() == qui).flat_map(|a| a.recus.clone()).collect();
        let retires: Vec<Vec<u8>> = l.iter().filter(|a| a.nom == qui || a.empreinte() == qui).filter_map(|a| B64.decode(&a.cle).ok()).collect();
        let n = l.len();
        l.retain(|a| a.nom != qui && a.empreinte() != qui);
        if l.len() == n {
            return Err(Erreur::Inconnu(qui.into()));
        }
        self.sauver(&l)?;
        // Ses canaux déjà ouverts sont coupés : plus rien n'y est lu ni écrit.
        for (cle, w) in self.canaux.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            if retires.contains(cle)
                && let Some(s) = w.upgrade()
            {
                s.store(true, Ordering::SeqCst);
            }
        }
        self.noter(&format!("retiré : {qui}"));
        Ok(recus)
    }

    fn ajouter(&self, nom: &str, cle: &[u8], adresse: SocketAddr, secret: &[u8; 32], genre: Genre) -> Result<(), Erreur> {
        let mut l = self.appareils();
        let cle = B64.encode(cle);
        l.retain(|a| a.cle != cle);
        // Deux appareils du même nom : le second est numéroté.
        let mut n = nom.trim().chars().take(60).collect::<String>();
        if n.is_empty() {
            n = "appareil".into();
        }
        let base = n.clone();
        let mut k = 2;
        while l.iter().any(|a| a.nom == n) {
            n = format!("{base} ({k})");
            k += 1;
        }
        l.push(Appareil { nom: n, cle: cle.clone(), adresse: adresse.to_string(), ajoute: chrono::Local::now().to_rfc3339(), vu: chrono::Local::now().to_rfc3339(), recus: vec![], secret: self.masquer_secret(&cle, secret), genre });
        self.sauver(&l)
    }

    /// Masque du secret d'une paire dans `appareils.json` : il dépend du coffre (clé aléatoire
    /// sans lien avec X25519), d'un aléa propre à l'entrée et de l'autre appareil.
    fn masque(&self, alea: &[u8], cle_b64: &str) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(condense(&[b"lkatta-masque", &self.coffre[..], alea, cle_b64.as_bytes()]))
    }

    fn sceau(&self, alea: &[u8], cle_b64: &str, secret: &[u8; 32]) -> [u8; 32] {
        condense(&[b"lkatta-sceau", &self.coffre[..], alea, cle_b64.as_bytes(), secret])
    }

    /// Aléa (16 octets), secret masqué (32), sceau (16) : une entrée altérée ou recopiée d'un
    /// autre appareil est rejetée.
    pub(crate) fn masquer_secret(&self, cle_b64: &str, secret: &[u8; 32]) -> String {
        let mut alea = [0u8; 16];
        getrandom::fill(&mut alea).expect("aléa du système");
        let m = self.masque(&alea, cle_b64);
        let mut v = alea.to_vec();
        v.extend(secret.iter().zip(m.iter()).map(|(a, b)| a ^ b));
        v.extend_from_slice(&self.sceau(&alea, cle_b64, secret)[..16]);
        B64.encode(v)
    }

    /// Secret de la paire formée avec cet appareil ; absent s'il a été lié par une version sans ce secret.
    pub(crate) fn secret_de(&self, a: &Appareil) -> Option<Zeroizing<[u8; 32]>> {
        let b = B64.decode(&a.secret).ok()?;
        if b.len() != 64 {
            return None;
        }
        let (alea, reste) = b.split_at(16);
        let m = self.masque(alea, &a.cle);
        let mut s = Zeroizing::new([0u8; 32]);
        for i in 0..32 {
            s[i] = reste[i] ^ m[i];
        }
        egaux(&self.sceau(alea, &a.cle, &s)[..16], &reste[32..]).then_some(s)
    }

    /// L'appareil lié qui a cette clé publique, s'il l'est encore.
    pub fn connu(&self, cle: &[u8]) -> Option<Appareil> {
        let c = B64.encode(cle);
        self.appareils().into_iter().find(|a| a.cle == c)
    }

    fn vu(&self, cle: &[u8], adresse: SocketAddr) {
        let c = B64.encode(cle);
        let mut l = self.appareils();
        if let Some(a) = l.iter_mut().find(|a| a.cle == c) {
            a.vu = chrono::Local::now().to_rfc3339();
            // L'adresse Tailscale ou locale peut changer ; le port reste le sien.
            if let Ok(mut s) = a.adresse.parse::<SocketAddr>() {
                s.set_ip(adresse.ip());
                a.adresse = s.to_string();
            }
            let _ = self.sauver(&l);
        }
    }

    /// Journal des connexions (heure, adresse, ce qui s'est passé) : jamais de clé.
    /// Dossier de la liaison (appareils liés, journal, et ce que le bureau y range).
    pub fn dossier(&self) -> &std::path::Path {
        &self.dossier
    }

    pub fn noter(&self, quoi: &str) {
        let f = self.dossier.join("journal.txt");
        let ligne = format!("{} {quoi}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let _ = std::fs::create_dir_all(&self.dossier);
        // Un inconnu qui frappe sans cesse ne remplit pas le disque : un seul ancien journal gardé.
        if std::fs::metadata(&f).is_ok_and(|m| m.len() > JOURNAL_MAX) {
            let _ = std::fs::rename(&f, self.dossier.join("journal.1.txt"));
        }
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(f) {
            let _ = f.write_all(ligne.as_bytes());
        }
    }

    pub fn etat(&self) -> Etat {
        let mut e = self.etat.lock().unwrap_or_else(|e| e.into_inner());
        if let Etat::Invitation { expire, .. } = &*e
            && Instant::now() > *expire
        {
            *e = Etat::Echec(Erreur::InvitationExpiree);
            *self.invitation.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        e.clone()
    }

    fn set_etat(&self, e: Etat) {
        *self.etat.lock().unwrap_or_else(|e| e.into_inner()) = e;
    }

    /// Force un état (aperçus d'écran : code de vérification, invitation…).
    pub fn forcer_etat(&self, e: Etat) {
        self.set_etat(e);
    }

    /// Réponse de l'utilisateur au code de vérification.
    pub fn decider(&self, oui: bool) {
        if let Some(tx) = self.decision.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(oui);
        }
    }

    /// Ferme l'invitation en cours (bouton Annuler).
    pub fn annuler(&self) {
        *self.invitation.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.decider(false);
        self.set_etat(Etat::Rien);
    }

    /// Ouvre une invitation (5 minutes, une seule tentative). Rend le code et le texte du QR.
    pub fn inviter(&self) -> (String, String) {
        let code = nouveau_code();
        *self.invitation.lock().unwrap_or_else(|e| e.into_inner()) = Some(Invitation { psk: psk(&code), expire: Instant::now() + INVITATION });
        let adresse = self.ecoute.lock().unwrap_or_else(|e| e.into_inner()).first().map(ToString::to_string).unwrap_or_default();
        let qr = format!("lkatta://lier?a={adresse}&c={}&k={}", code.replace('-', ""), empreinte(&self.public));
        self.set_etat(Etat::Invitation { code: code.clone(), qr: qr.clone(), expire: Instant::now() + INVITATION });
        self.noter("invitation ouverte");
        (code, qr)
    }

    // --- Serveur ---------------------------------------------------------------------------

    /// Écoute sur ces adresses ; `gerer` reçoit chaque canal d'un appareil lié.
    pub fn ecouter(self: &Arc<Self>, adresses: &[SocketAddr], gerer: Arc<dyn Fn(Canal) + Send + Sync>) -> Result<Vec<SocketAddr>, Erreur> {
        let mut ok = vec![];
        let mut erreurs = vec![];
        for a in adresses {
            match TcpListener::bind(a) {
                Ok(l) => {
                    let reelle = l.local_addr().map_err(err)?;
                    ok.push(reelle);
                    let moi = self.clone();
                    let g = gerer.clone();
                    std::thread::spawn(move || {
                        for flux in l.incoming().flatten() {
                            let moi = moi.clone();
                            let g = g.clone();
                            std::thread::spawn(move || moi.accueillir(flux, g));
                        }
                    });
                }
                Err(e) => erreurs.push(format!("{a} : {e}")),
            }
        }
        if ok.is_empty() {
            return Err(Erreur::EcouteImpossible(erreurs.join(" ; ")));
        }
        *self.ecoute.lock().unwrap_or_else(|e| e.into_inner()) = ok.clone();
        Ok(ok)
    }

    fn accueillir(&self, flux: TcpStream, gerer: Arc<dyn Fn(Canal) + Send + Sync>) {
        let Ok(pair) = flux.peer_addr() else { return };
        // Pas plus de quelques connexions à la fois avant authentification (un inconnu ne peut
        // pas épuiser la machine en ouvrant des connexions qui traînent).
        static EN_ATTENTE: AtomicUsize = AtomicUsize::new(0);
        struct Place;
        impl Drop for Place {
            fn drop(&mut self) {
                EN_ATTENTE.fetch_sub(1, Ordering::SeqCst);
            }
        }
        if EN_ATTENTE.fetch_add(1, Ordering::SeqCst) >= 16 {
            EN_ATTENTE.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let place = Place;
        let _ = flux.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = flux.set_write_timeout(Some(Duration::from_secs(10)));
        self.servir(flux, pair, move |c| {
            // Authentifié : la place est rendue, le canal peut durer.
            drop(place);
            gerer(c)
        });
    }

    /// Sert une connexion entrante sur un flux quelconque : l'octet de mode, puis le canal d'un
    /// appareil lié (remis à `gerer`) ou l'appairage si une invitation est ouverte.
    pub fn servir<F: Flux>(&self, mut flux: F, pair: SocketAddr, gerer: impl FnOnce(Canal<F>)) {
        let mut mode = [0u8; 1];
        if flux.read_exact(&mut mode).is_err() {
            return;
        }
        match mode[0] {
            MODE_CANAL => match self.repondre_canal(flux, pair) {
                Ok(c) => gerer(c),
                Err(e) => self.noter(&format!("{pair} refusé : {e}")),
            },
            MODE_APPAIRAGE => {
                let inv = self.invitation.lock().unwrap_or_else(|e| e.into_inner()).take();
                match inv {
                    Some(i) if Instant::now() < i.expire => {
                        self.set_etat(Etat::Connexion);
                        let r = self.appairer(flux, pair, &i.psk, false, None, None);
                        self.fin_appairage(r, pair);
                    }
                    _ => self.noter(&format!("{pair} appairage refusé : pas d'invitation ouverte")),
                }
            }
            _ => self.noter(&format!("{pair} refusé : mode inconnu")),
        }
    }

    fn repondre_canal<F: Flux>(&self, mut flux: F, pair: SocketAddr) -> Result<Canal<F>, Erreur> {
        let _limite = Echeance::dans(POIGNEE);
        let k = kem_repondeur(&mut flux)?;
        // Qui appelle ? Celui dont le secret de paire donne cette étiquette ; personne d'autre ne passe.
        let recue = lire_trame(&mut flux).map_err(err)?;
        let (a, secret) = self.appareils().into_iter().filter_map(|a| self.secret_de(&a).map(|s| (a, s))).find(|(_, s)| egaux(&etiquette(s, &k), &recue)).ok_or("aucun appareil lié ne correspond (secret de paire inconnu)")?;
        let h = snow::Builder::new(params(NOISE)).local_private_key(&self.prive).map_err(err)?.prologue(&k.prologue).map_err(err)?.psk(0, &cle_de_session(&secret, &k)).map_err(err)?.build_responder().map_err(err)?;
        let (h, distante) = poignee(&mut flux, h, false)?;
        if B64.encode(&distante) != a.cle {
            return Err(format!("clé {} différente de celle de {}", empreinte(&distante), a.nom).into());
        }
        self.vu(&distante, pair);
        let _ = flux.delai_ecriture(None);
        let _ = flux.delai_lecture(None);
        let coupe = self.suivre(&distante);
        Ok(Canal { flux, noise: h.into_transport_mode().map_err(err)?, distante, pair, coupe })
    }

    /// Se connecte à un appareil lié (sa clé doit être celle notée à l'appairage).
    pub fn connecter(&self, a: &Appareil) -> Result<Canal, Erreur> {
        let adr: SocketAddr = a.adresse.parse().map_err(err)?;
        let flux = TcpStream::connect_timeout(&adr, Duration::from_secs(5)).map_err(|e| Erreur::Injoignable { qui: a.nom.clone(), cause: e.to_string() })?;
        let _ = flux.set_read_timeout(Some(Duration::from_secs(10)));
        self.connecter_sur(a, flux, adr)
    }

    /// Ouvre le canal avec un appareil lié sur un flux déjà établi (`adr` : où il a été joint).
    pub fn connecter_sur<F: Flux>(&self, a: &Appareil, mut flux: F, adr: SocketAddr) -> Result<Canal<F>, Erreur> {
        flux.write_all(&[MODE_CANAL]).map_err(err)?;
        let _limite = Echeance::dans(POIGNEE);
        let attendue = B64.decode(&a.cle).map_err(err)?;
        let secret = self.secret_de(a).ok_or_else(|| Erreur::ARelier(a.nom.clone()))?;
        let k = kem_initiateur(&mut flux).map_err(|e| Erreur::De { nom: a.nom.clone(), cause: Box::new(e) })?;
        ecrire_trame(&mut flux, &etiquette(&secret, &k)).map_err(err)?;
        let h = snow::Builder::new(params(NOISE)).local_private_key(&self.prive).map_err(err)?.prologue(&k.prologue).map_err(err)?.psk(0, &cle_de_session(&secret, &k)).map_err(err)?.build_initiator().map_err(err)?;
        let (h, distante) = poignee(&mut flux, h, true).map_err(|e| Erreur::Refuse { nom: a.nom.clone(), cause: Box::new(e) })?;
        if distante != attendue {
            self.noter(&format!("{adr} : clé différente de celle de {}", a.nom));
            return Err(Erreur::CleDifferente(a.nom.clone()));
        }
        self.vu(&distante, adr);
        let _ = flux.delai_lecture(None);
        let coupe = self.suivre(&distante);
        Ok(Canal { flux, noise: h.into_transport_mode().map_err(err)?, distante, pair: adr, coupe })
    }

    // --- Appairage -------------------------------------------------------------------------

    /// Rejoint un appareil qui a ouvert une invitation. `adresse` : IP[:port] ou texte du QR.
    /// Tourne dans un fil : suivre `etat()`, répondre par `decider()`.
    pub fn rejoindre(self: &Arc<Self>, adresse: &str, code: &str) {
        let moi = self.clone();
        let (adresse, code, cle) = lire_qr(adresse).map(|(a, c, k)| (a, c, Some(k))).unwrap_or((adresse.to_string(), code.to_string(), None));
        self.set_etat(Etat::Connexion);
        std::thread::spawn(move || {
            let r = (|| {
                let adr = adresse_complete(&adresse)?;
                let mut flux = TcpStream::connect_timeout(&adr, Duration::from_secs(8)).map_err(|e| Erreur::Injoignable { qui: adresse.clone(), cause: e.to_string() })?;
                let _ = flux.set_read_timeout(Some(Duration::from_secs(15)));
                flux.write_all(&[MODE_APPAIRAGE]).map_err(err)?;
                moi.appairer(flux, adr, &psk(&code), true, cle.as_deref(), Some(adr))
            })();
            let pair = adresse_complete(&adresse).unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 0)));
            moi.fin_appairage(r, pair);
        });
    }

    /// Comme `rejoindre`, sur un flux déjà établi et sans fil : rend la main quand l'appairage
    /// est fini (lié ou non). `empreinte_attendue` : celle du code QR, s'il a été scanné.
    pub fn rejoindre_sur<F: Flux>(&self, mut flux: F, adr: SocketAddr, code: &str, empreinte_attendue: Option<&str>) {
        self.set_etat(Etat::Connexion);
        let r = flux.write_all(&[MODE_APPAIRAGE]).map_err(err).and_then(|_| self.appairer(flux, adr, &psk(code), true, empreinte_attendue, Some(adr)));
        self.fin_appairage(r, adr);
    }

    fn fin_appairage(&self, r: Result<String, Erreur>, pair: SocketAddr) {
        match r {
            Ok(nom) => {
                self.noter(&format!("{pair} lié : {nom}"));
                self.set_etat(Etat::Lie { nom });
            }
            Err(e) => {
                self.noter(&format!("{pair} appairage échoué : {e}"));
                self.set_etat(Etat::Echec(e));
            }
        }
        *self.decision.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Poignée de main avec la clé pré-partagée, code de vérification, accord des deux côtés.
    fn appairer<F: Flux>(&self, mut flux: F, pair: SocketAddr, psk: &[u8; 32], initiateur: bool, empreinte_attendue: Option<&str>, adresse_connue: Option<SocketAddr>) -> Result<String, Erreur> {
        let limite = Echeance::dans(POIGNEE);
        let mut k = if initiateur { kem_initiateur(&mut flux) } else { kem_repondeur(&mut flux) }?;
        let psk3 = pake(&mut flux, psk, initiateur, &mut k)?;
        let b = snow::Builder::new(params(NOISE_APPAIRAGE)).local_private_key(&self.prive).map_err(err)?.prologue(&k.prologue).map_err(err)?.psk(0, &k.secret).map_err(err)?.psk(3, &psk3).map_err(err)?;
        let h = if initiateur { b.build_initiator() } else { b.build_responder() }.map_err(err)?;
        let (h, distante) = poignee(&mut flux, h, initiateur)?;
        // Le code était bon : la suite attend la personne (comparer, confirmer), avec ses propres délais.
        drop(limite);
        if let Some(k) = empreinte_attendue
            && empreinte(&distante) != k
        {
            return Err(Erreur::CleQr);
        }
        let empreinte_poignee = h.get_handshake_hash().to_vec();
        let mut c = Canal { flux, noise: h.into_transport_mode().map_err(err)?, distante: distante.clone(), pair, coupe: Default::default() };
        c.delai(Some(CONFIRMATION + Duration::from_secs(10)));
        // Chacun donne son nom et son port d'écoute.
        let port = self.ecoute.lock().unwrap_or_else(|e| e.into_inner()).first().map(|a| a.port()).unwrap_or(PORT);
        // Et la moitié du secret de paire, tirée au hasard (le canal est déjà chiffré, hybride).
        let mut alea = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *alea).map_err(err)?;
        // Chacun s'engage d'abord sur son aléa (son condensé), et ne le révèle qu'après avoir reçu
        // l'engagement de l'autre : le code de vérification en dépend, donc personne ne peut
        // l'orienter en essayant des clés jusqu'à tomber sur le même code des deux côtés.
        let trente_deux = |v: &Value, champ: &str| -> Result<[u8; 32], Erreur> {
            v[champ].as_str().and_then(|x| B64.decode(x).ok()).and_then(|x| x.try_into().ok()).ok_or(Erreur::TropAncien)
        };
        // Le genre s'ajoute au premier message du canal (JSON) : une version qui ne le connaît
        // pas l'ignore, et son silence vaut « ordinateur ». Il n'entre dans aucun condensé.
        c.envoyer(&json!({"nom": self.nom, "port": port, "version": self.version, "engagement": B64.encode(engagement(&alea)), "genre": self.genre}))?;
        let lui = c.recevoir()?;
        let son_engagement = trente_deux(&lui, "engagement")?;
        c.envoyer(&json!({"alea": B64.encode(*alea)}))?;
        let son_alea = Zeroizing::new(trente_deux(&c.recevoir()?, "alea")?);
        if !egaux(&engagement(&son_alea), &son_engagement) || egaux(&son_alea[..], &alea[..]) {
            return Err(Erreur::Engagement);
        }
        let (a_i, a_r) = if initiateur { (&alea, &son_alea) } else { (&son_alea, &alea) };
        let secret = secret_de_paire(&a_i[..], &a_r[..], &empreinte_poignee);
        let code = verification(&condense(&[b"lkatta-verification", &empreinte_poignee, &a_i[..], &a_r[..]]));
        let nom = nom_propre(lui["nom"].as_str().unwrap_or("?"));
        let son_port = lui["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(PORT);
        let son_genre = Genre::annonce(&lui["genre"]);
        // Comparer à l'œil, puis confirmer ici ; l'autre fait de même.
        let (tx, rx): (Sender<bool>, Receiver<bool>) = channel();
        *self.decision.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        self.set_etat(Etat::Verifier { nom: nom.clone(), code });
        let oui = rx.recv_timeout(CONFIRMATION).unwrap_or(false);
        c.envoyer(&json!({"ok": oui}))?;
        if !oui {
            return Err(Erreur::AnnuleIci);
        }
        self.set_etat(Etat::AttenteAutre { nom: nom.clone() });
        let autre = c.recevoir().map(|v| v["ok"].as_bool() == Some(true)).unwrap_or(false);
        if !autre {
            return Err(Erreur::RefuseSur(nom));
        }
        let mut adresse = adresse_connue.unwrap_or(pair);
        if adresse_connue.is_none() {
            adresse.set_port(son_port);
        }
        self.ajouter(&nom, &distante, adresse, &secret, son_genre)?;
        Ok(nom)
    }
}
