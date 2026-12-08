//! Essais du protocole : sur TCP local, et sur un tuyau en mémoire (aucun réseau, aucun trousseau).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::json;
use zeroize::Zeroizing;

use crate::echange::{NOISE, NOISE_APPAIRAGE, PROLOGUE, params, poignee};
use crate::liaison::JOURNAL_MAX;
use crate::*;

/// Une liaison d'essai : identité jetable, rangée nulle part.
fn essai_paire(dossier: &std::path::Path, nom: &str, genre: Genre) -> Arc<Liaison> {
    Liaison::new(dossier.to_path_buf(), Identite::nouvelle(), nom.into(), genre, "essai")
}

fn dossier_essai(nom: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lkatta-liaison-crate-{nom}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn attendre(l: &Liaison, f: impl Fn(&Etat) -> bool) -> Etat {
    for _ in 0..200 {
        let e = l.etat();
        if f(&e) {
            return e;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    l.etat()
}

/// Deux liaisons à l'écoute sur TCP local, qui renvoient ce qu'elles reçoivent.
fn deux(nom: &str) -> (Arc<Liaison>, Arc<Liaison>, PathBuf) {
    let d = dossier_essai(nom);
    let a = essai_paire(&d.join("a"), "pc-a", Genre::Ordinateur);
    let b = essai_paire(&d.join("b"), "tablette-b", Genre::Ordinateur);
    let loc = SocketAddr::from(([127, 0, 0, 1], 0));
    a.ecouter(&[loc], Arc::new(gerer_essai::<TcpStream>)).unwrap();
    b.ecouter(&[loc], Arc::new(gerer_essai::<TcpStream>)).unwrap();
    (a, b, d)
}

fn gerer_essai<F: Flux>(mut c: Canal<F>) {
    while let Ok(m) = c.recevoir() {
        if c.envoyer(&json!({"echo": m})).is_err() {
            break;
        }
    }
}

#[test]
fn appaire_puis_parle_chiffre() {
    let (a, b, d) = deux("ok");
    let (code, qr) = a.inviter();
    assert_eq!(code.len(), 9);
    let (adr, c, k) = lire_qr(&qr).unwrap();
    assert_eq!(k, empreinte(&a.public));
    // B scanne le QR : la clé de A est vérifiée en plus du code.
    b.rejoindre(&qr, "");
    let ea = attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
    let eb = attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
    let (Etat::Verifier { code: ca, nom: na }, Etat::Verifier { code: cb, nom: nb }) = (ea, eb) else { panic!("vérification attendue") };
    assert_eq!(ca, cb, "même code de vérification des deux côtés");
    assert_eq!((na.as_str(), nb.as_str()), ("tablette-b", "pc-a"));
    assert_eq!(c.len(), 8);
    let _ = adr;
    a.decider(true);
    b.decider(true);
    assert!(matches!(attendre(&a, |e| matches!(e, Etat::Lie { .. })), Etat::Lie { .. }));
    assert!(matches!(attendre(&b, |e| matches!(e, Etat::Lie { .. })), Etat::Lie { .. }));
    // Canal chiffré, dans les deux sens.
    let vers_a = b.appareils().pop().unwrap();
    let mut ch = b.connecter(&vers_a).unwrap();
    ch.envoyer(&json!({"type": "ping", "long": "x".repeat(100_000)})).unwrap();
    assert_eq!(ch.recevoir().unwrap()["echo"]["type"], "ping");
    let vers_b = a.appareils().pop().unwrap();
    let mut ch = a.connecter(&vers_b).unwrap();
    ch.envoyer(&json!({"type": "ping"})).unwrap();
    assert!(ch.recevoir().is_ok());
    // Les deux gardent le même secret de paire, masqué différemment dans chaque fichier.
    assert_eq!(a.secret_de(&vers_b), b.secret_de(&vers_a));
    assert!(a.secret_de(&vers_b).is_some() && vers_a.secret != vers_b.secret);
    assert!(!std::fs::read_to_string(a.fichier()).unwrap().contains(&B64.encode(*a.secret_de(&vers_b).unwrap())));
    // Deux ordinateurs : le genre n'est pas écrit (fichier identique à celui d'avant le genre).
    assert!(vers_a.genre.ordinateur() && !std::fs::read_to_string(a.fichier()).unwrap().contains("genre"));
    // La bonne clé X25519 mais un mauvais secret de paire (identité contrefaite) : refusé.
    let mut faux = vers_a.clone();
    faux.secret = b.masquer_secret(&faux.cle, &[9u8; 32]);
    let refuse = match b.connecter(&faux) {
        Err(_) => true,
        Ok(mut c) => c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err(),
    };
    assert!(refuse, "sans le secret de paire, la clé seule ne suffit pas");
    // Lié par une version sans secret de paire : à relier, dit clairement.
    faux.secret.clear();
    let e = b.connecter(&faux).err().unwrap();
    assert!(matches!(e, Erreur::ARelier(_)) && e.to_string().contains("relie-le"), "{e}");
    // Retiré : refusé aussitôt, même sur un canal déjà ouvert.
    let mut ouvert = b.connecter(&vers_a).unwrap();
    ouvert.envoyer(&json!({"type": "ping"})).unwrap();
    assert!(ouvert.recevoir().is_ok());
    assert_eq!(a.retirer("inconnu"), Err(Erreur::Inconnu("inconnu".into())));
    a.retirer("tablette-b").unwrap();
    assert!(ouvert.envoyer(&json!({"type": "ping"})).is_err() || ouvert.recevoir().is_err(), "le canal ouvert se ferme au retrait");
    // Une entrée altérée ou recopiée d'un autre appareil est rejetée (sceau).
    let mut abime = vers_a.clone();
    let mut octets = B64.decode(&abime.secret).unwrap();
    octets[20] ^= 1;
    abime.secret = B64.encode(octets);
    assert!(b.secret_de(&abime).is_none());
    assert_ne!(b.masquer_secret(&vers_a.cle, &[1u8; 32]), b.masquer_secret(&vers_a.cle, &[1u8; 32]), "un aléa par entrée");
    assert_eq!(nom_propre("pc\n\u{1b}[31m-a  "), "pc[31m-a");
    let mut ch = b.connecter(&vers_a);
    let refuse = match &mut ch {
        Err(_) => true,
        Ok(c) => c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err(),
    };
    assert!(refuse, "un appareil retiré ne passe plus");
    let _ = std::fs::remove_dir_all(&d);
}

/// Deux bouts d'une connexion locale.
fn tuyau() -> (TcpStream, TcpStream) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    (a, l.accept().unwrap().0)
}

#[test]
fn echange_post_quantique_lie_a_la_poignee() {
    let (mut a, mut b) = tuyau();
    let t = std::thread::spawn(move || kem_repondeur(&mut b).unwrap());
    let ka = kem_initiateur(&mut a).unwrap();
    let kb = t.join().unwrap();
    assert_eq!(ka.secret, kb.secret);
    assert_eq!(ka.prologue, kb.prologue);
    assert!(ka.prologue.starts_with(PROLOGUE) && ka.prologue.len() == PROLOGUE.len() + 32);
    assert_ne!(ka.secret, [0u8; 32]);
    // Chaque connexion a son secret : la clé ML-KEM ne sert qu'une fois.
    let (mut a, mut b) = tuyau();
    let t = std::thread::spawn(move || kem_repondeur(&mut b).unwrap());
    let k2 = kem_initiateur(&mut a).unwrap();
    t.join().unwrap();
    assert_ne!(k2.secret, ka.secret);
}

#[test]
fn chiffre_modifie_en_route_fait_echouer_la_poignee() {
    use ml_kem::kem::{Decapsulate, Encapsulate, KeyExport, Kem as _};
    let (dk, ek) = ml_kem::MlKem768::generate_keypair();
    let (ct, secret) = ek.encapsulate();
    let mut faux = ct.to_vec();
    faux[7] ^= 1;
    let recu = dk.decapsulate(&ml_kem::ml_kem_768::Ciphertext::try_from(faux.as_slice()).unwrap());
    // ML-KEM rend alors un autre secret, sans erreur : c'est Noise qui refuse.
    assert_ne!(recu.as_slice(), secret.as_slice());
    let cle = ek.to_bytes();
    let (ka, kb) = (lier_kem(secret.as_slice(), cle.as_slice(), ct.as_slice()).unwrap(), lier_kem(recu.as_slice(), cle.as_slice(), &faux).unwrap());
    let (pa, pb) = (nouvelle_paire(), nouvelle_paire());
    let mut i = snow::Builder::new(params(NOISE)).local_private_key(&pa.0).unwrap().prologue(&ka.prologue).unwrap().psk(0, &ka.secret).unwrap().build_initiator().unwrap();
    let mut r = snow::Builder::new(params(NOISE)).local_private_key(&pb.0).unwrap().prologue(&kb.prologue).unwrap().psk(0, &kb.secret).unwrap().build_responder().unwrap();
    let (mut m, mut x) = (vec![0u8; 65535], vec![0u8; 65535]);
    let n = i.write_message(&[], &mut m).unwrap();
    // Dès le premier message (psk0), ou au plus tard au deuxième : jamais de canal ouvert.
    let ok = r.read_message(&m[..n], &mut x).is_ok() && {
        let n = r.write_message(&[], &mut m).unwrap();
        i.read_message(&m[..n], &mut x).is_ok()
    };
    assert!(!ok);
}

/// Un échange SPAKE2 entre deux bouts, chacun avec son code ; rend les deux clés `psk3`.
fn essai_pake(code_a: &str, code_b: &str) -> ([u8; 32], [u8; 32], Vec<u8>, Vec<u8>) {
    let (mut a, mut b) = tuyau();
    let (pa, pb) = (psk(code_a), psk(code_b));
    let kem = || Kem { secret: [3u8; 32], prologue: PROLOGUE.to_vec() };
    let t = std::thread::spawn(move || {
        let mut k = kem();
        let c = pake(&mut b, &pb, false, &mut k).unwrap();
        (*c, k.prologue.clone())
    });
    let mut k = kem();
    let ca = *pake(&mut a, &pa, true, &mut k).unwrap();
    let (cb, prologue_b) = t.join().unwrap();
    (ca, cb, k.prologue.clone(), prologue_b)
}

#[test]
fn code_d_invitation_par_spake2() {
    let (ca, cb, pa, pb) = essai_pake("abcd-efgh", "ABCDEFGH");
    assert_eq!(ca, cb, "même code : même clé");
    assert_eq!(pa, pb);
    assert_eq!(pa.len(), PROLOGUE.len() + 32, "les deux messages entrent dans le prologue");
    // Code faux : aucune erreur visible, seulement deux clés différentes (Noise refusera).
    let (ca, cb, _, _) = essai_pake("ABCDEFGH", "ABCDEFGJ");
    assert_ne!(ca, cb);
    // Chaque échange donne une autre clé, même avec le même code.
    assert_ne!(essai_pake("ABCDEFGH", "ABCDEFGH").0, essai_pake("ABCDEFGH", "ABCDEFGH").0);
}

/// Une poignée de main Noise entre deux bouts : un canal s'ouvre-t-il ?
fn noise_passe(prologue_i: &[u8], psk_i: &[u8; 32], prologue_r: &[u8], psk_r: &[u8; 32]) -> bool {
    let (pa, pb) = (nouvelle_paire(), nouvelle_paire());
    let mut i = snow::Builder::new(params(NOISE)).local_private_key(&pa.0).unwrap().prologue(prologue_i).unwrap().psk(0, psk_i).unwrap().build_initiator().unwrap();
    let mut r = snow::Builder::new(params(NOISE)).local_private_key(&pb.0).unwrap().prologue(prologue_r).unwrap().psk(0, psk_r).unwrap().build_responder().unwrap();
    let (mut m, mut x) = (vec![0u8; 65535], vec![0u8; 65535]);
    let n = i.write_message(&[], &mut m).unwrap();
    if r.read_message(&m[..n], &mut x).is_err() {
        return false;
    }
    let n = r.write_message(&[], &mut m).unwrap();
    if i.read_message(&m[..n], &mut x).is_err() {
        return false;
    }
    let n = i.write_message(&[], &mut m).unwrap();
    r.read_message(&m[..n], &mut x).is_ok()
}

#[test]
fn prologue_ou_cle_de_session_differents_pas_de_canal() {
    let k = Kem { secret: [3u8; 32], prologue: [PROLOGUE, &[9u8; 32]].concat() };
    let cle = cle_de_session(&[5u8; 32], &k);
    assert!(noise_passe(&k.prologue, &cle, &k.prologue, &cle), "mêmes valeurs : le canal s'ouvre");
    // Le prologue seul diffère (clé ML-KEM ou chiffré changés en route, secret intact).
    let mut autre = k.prologue.clone();
    *autre.last_mut().unwrap() ^= 1;
    assert!(!noise_passe(&k.prologue, &cle, &autre, &cle));
    // La clé de session seule diffère : mauvais secret de paire…
    assert!(!noise_passe(&k.prologue, &cle, &k.prologue, &cle_de_session(&[6u8; 32], &k)));
    // … ou mauvais secret ML-KEM.
    let k2 = Kem { secret: [4u8; 32], prologue: k.prologue.clone() };
    assert!(!noise_passe(&k.prologue, &cle, &k.prologue, &cle_de_session(&[5u8; 32], &k2)));
}

#[test]
fn poignee_de_main_bornee_dans_le_temps() {
    let (a, _b, d) = deux("lenteur");
    let adr = a.ecoute.lock().unwrap()[0];
    let mut s = TcpStream::connect(adr).unwrap();
    s.write_all(b"C").unwrap();
    // Un octet de temps en temps : chaque lecture arrive bien avant son délai, mais l'ensemble
    // dépasse l'échéance, et la connexion est fermée.
    let debut = Instant::now();
    let mut ferme = false;
    s.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    while debut.elapsed() < POIGNEE * 3 {
        let _ = s.write_all(&[4]);
        let mut b = [0u8; 1];
        if matches!(s.read(&mut b), Ok(0)) {
            ferme = true;
            break;
        }
    }
    assert!(ferme, "la connexion lente n'a pas été fermée");
    assert!(debut.elapsed() >= POIGNEE - Duration::from_millis(300) && debut.elapsed() < POIGNEE * 2, "{:?}", debut.elapsed());
    // Le refus est noté juste après la fermeture.
    let lire = || std::fs::read_to_string(d.join("a").join("journal.txt")).unwrap_or_default();
    for _ in 0..50 {
        if lire().contains("trop longue") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(lire().contains("trop longue"), "{}", lire());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn cle_publique_tiree_de_la_cle_privee() {
    let (prive, public) = nouvelle_paire();
    assert_eq!(publique_de(&prive), Some(public));
    assert_eq!(publique_de(&prive[..31]), None);
}

#[test]
fn journal_tourne_au_lieu_de_grossir() {
    let d = dossier_essai("journal");
    let l = essai_paire(&d, "pc", Genre::Ordinateur);
    l.noter("première ligne");
    std::fs::write(d.join("journal.txt"), vec![b'x'; JOURNAL_MAX as usize + 1]).unwrap();
    l.noter("après la rotation");
    assert_eq!(std::fs::metadata(d.join("journal.1.txt")).unwrap().len(), JOURNAL_MAX + 1);
    let j = std::fs::read_to_string(d.join("journal.txt")).unwrap();
    assert!(j.ends_with("après la rotation\n") && j.len() < 100);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn ancienne_version_refusee_sans_canal() {
    // Un appareil d'avant l'échange post-quantique envoie tout de suite son message Noise (32 octets).
    let (mut a, mut b) = tuyau();
    ecrire_trame(&mut a, &[7u8; 32]).unwrap();
    assert!(kem_repondeur(&mut b).is_err());
}

#[test]
fn mauvais_code_et_refus() {
    let (a, b, d) = deux("refus");
    let (code, _) = a.inviter();
    let adr = a.ecoute.lock().unwrap()[0].to_string();
    let faux = if code.starts_with('A') { "BBBB-BBBB" } else { "AAAA-AAAA" };
    b.rejoindre(&adr, faux);
    assert!(matches!(attendre(&b, |e| matches!(e, Etat::Echec(_))), Etat::Echec(_)));
    assert!(a.appareils().is_empty() && b.appareils().is_empty());
    // L'invitation est consommée : même le bon code ne passe plus.
    b.rejoindre(&adr, &code);
    assert!(matches!(attendre(&b, |e| matches!(e, Etat::Echec(_))), Etat::Echec(_)));
    // Nouvelle invitation, bon code, mais refus d'un côté : personne n'est lié.
    let (code, _) = a.inviter();
    b.rejoindre(&adr, &code.to_lowercase());
    attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
    attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
    a.decider(true);
    b.decider(false);
    attendre(&a, |e| matches!(e, Etat::Echec(_)));
    assert_eq!(attendre(&b, |e| matches!(e, Etat::Echec(_))), Etat::Echec(Erreur::AnnuleIci));
    assert!(a.appareils().is_empty() && b.appareils().is_empty());
    // Un inconnu (clé jamais appairée) est refusé sur le canal.
    let intrus = essai_paire(&d.join("c"), "intrus", Genre::Ordinateur);
    let faux_a = Appareil { nom: "pc-a".into(), cle: B64.encode(&a.public), adresse: adr.clone(), ajoute: String::new(), vu: String::new(), recus: vec![], secret: intrus.masquer_secret(&B64.encode(&a.public), &[7u8; 32]), genre: Genre::Ordinateur };
    let r = intrus.connecter(&faux_a);
    let refuse = match r {
        Err(_) => true,
        Ok(mut c) => c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err(),
    };
    assert!(refuse);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn adresses_et_codes() {
    assert!(privee(&"100.64.0.11".parse().unwrap()));
    assert!(privee(&"192.168.1.50".parse().unwrap()));
    assert!(!privee(&"8.8.8.8".parse().unwrap()));
    assert!(tailscale(&"fd7a:115c:a1e0::3835:1".parse().unwrap()) && privee(&"fd7a:115c:a1e0::3835:1".parse().unwrap()));
    assert!(!tailscale(&"fd00::1".parse().unwrap()) && !tailscale(&"2001:db8::1".parse().unwrap()) && !tailscale(&"192.168.1.50".parse().unwrap()));
    assert_eq!(adresse_complete("[fd7a:115c:a1e0::1]:47830").unwrap().port(), PORT);
    assert_eq!(adresse_complete("100.64.0.11").unwrap().port(), PORT);
    assert_eq!(psk("abcd-efgh"), psk("ABCDEFGH"));
    assert_ne!(psk("ABCDEFGH"), psk("ABCDEFGJ"));
    assert_eq!(verification(&[0, 1, 226, 64, 9]), "123 456");
    assert!(qr_texte("lkatta://lier?a=1&c=2&k=3").contains('█'));
    assert!(lire_qr("https://exemple.mg").is_none());
}

// --- Tuyau en mémoire : le protocole sans aucun réseau ---------------------------------------

/// Un bout d'un tuyau en mémoire (deux files d'octets).
struct Tuyau {
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    reste: Vec<u8>,
    delai: std::cell::Cell<Option<Duration>>,
    /// Fermé d'un côté : fermé des deux.
    ferme: Arc<AtomicBool>,
}

fn tuyau_memoire() -> (Tuyau, Tuyau) {
    let ((ta, rb), (tb, ra)) = (channel(), channel());
    let ferme = Arc::new(AtomicBool::new(false));
    let bout = |tx, rx| Tuyau { tx, rx, reste: vec![], delai: Default::default(), ferme: ferme.clone() };
    (bout(ta, ra), bout(tb, rb))
}

impl Read for Tuyau {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let debut = Instant::now();
        while self.reste.is_empty() {
            if self.ferme.load(Ordering::SeqCst) {
                return Ok(0);
            }
            if self.delai.get().is_some_and(|d| debut.elapsed() >= d) {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            match self.rx.recv_timeout(Duration::from_millis(10)) {
                Ok(v) => self.reste = v,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = b.len().min(self.reste.len());
        b[..n].copy_from_slice(&self.reste[..n]);
        self.reste.drain(..n);
        Ok(n)
    }
}

impl Write for Tuyau {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.ferme.load(Ordering::SeqCst) || self.tx.send(b.to_vec()).is_err() {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Flux for Tuyau {
    fn delai_lecture(&self, d: Option<Duration>) -> std::io::Result<()> {
        self.delai.set(d);
        Ok(())
    }

    fn couper(&self) {
        self.ferme.store(true, Ordering::SeqCst);
    }
}

const NULLE_PART: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 7)), PORT);

/// Appairage et canal entiers sur un tuyau en mémoire, entre un ordinateur et une tablette :
/// le genre annoncé est gardé de chaque côté, et un retrait ferme le canal ouvert.
#[test]
fn appairage_et_canal_en_memoire_avec_genre() {
    let d = dossier_essai("memoire");
    let a = essai_paire(&d.join("a"), "pc-a", Genre::Ordinateur);
    let b = essai_paire(&d.join("b"), "tablette-b", Genre::Tablette);
    let (code, _) = a.inviter();
    let (fa, fb) = tuyau_memoire();
    let (a2, b2) = (a.clone(), b.clone());
    let ta = std::thread::spawn(move || a2.servir(fa, NULLE_PART, gerer_essai));
    let tb = std::thread::spawn(move || b2.rejoindre_sur(fb, NULLE_PART, &code, None));
    let ea = attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
    let eb = attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
    let (Etat::Verifier { code: ca, .. }, Etat::Verifier { code: cb, .. }) = (ea, eb) else { panic!("vérification attendue") };
    assert_eq!(ca, cb);
    a.decider(true);
    b.decider(true);
    ta.join().unwrap();
    tb.join().unwrap();
    assert_eq!((a.etat(), b.etat()), (Etat::Lie { nom: "tablette-b".into() }, Etat::Lie { nom: "pc-a".into() }));
    let (vers_b, vers_a) = (a.appareils().pop().unwrap(), b.appareils().pop().unwrap());
    assert_eq!((vers_b.genre, vers_a.genre), (Genre::Tablette, Genre::Ordinateur));
    assert!(std::fs::read_to_string(a.fichier()).unwrap().contains("\"genre\": \"tablette\""));
    // Canal : la tablette appelle, l'ordinateur répond, sur un autre tuyau.
    let (fa, fb) = tuyau_memoire();
    let a2 = a.clone();
    let ta = std::thread::spawn(move || a2.servir(fa, NULLE_PART, gerer_essai));
    let mut c = b.connecter_sur(&vers_a, fb, NULLE_PART).unwrap();
    c.envoyer(&json!({"type": "ping", "long": "x".repeat(150_000)})).unwrap();
    assert_eq!(c.recevoir().unwrap()["echo"]["long"].as_str().unwrap().len(), 150_000);
    // Retirée sur l'ordinateur : son canal ouvert ne sert plus (le flux est coupé).
    a.retirer("tablette-b").unwrap();
    assert!(c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err());
    ta.join().unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

/// Un appareil resté à la 0.3.8 : il n'annonce pas de genre et ne lit que les champs qu'il
/// connaît. Il se lie quand même (il est rangé comme ordinateur) et ouvre ensuite son canal.
/// Ce pair d'essai refait à la main les messages de la 0.3.8, sans passer par `appairer`.
#[test]
fn pair_sans_genre_comme_la_0_3_8() {
    let d = dossier_essai("ancien");
    let a = essai_paire(&d.join("a"), "pc-a", Genre::Ordinateur);
    let (code, _) = a.inviter();
    let (fa, mut f) = tuyau_memoire();
    let a2 = a.clone();
    let ta = std::thread::spawn(move || a2.servir(fa, NULLE_PART, gerer_essai));
    let (prive, public) = nouvelle_paire();
    // Appairage, côté qui rejoint.
    f.write_all(b"P").unwrap();
    let mut k = kem_initiateur(&mut f).unwrap();
    let psk3 = pake(&mut f, &psk(&code), true, &mut k).unwrap();
    let h = snow::Builder::new(params(NOISE_APPAIRAGE)).local_private_key(&prive).unwrap().prologue(&k.prologue).unwrap().psk(0, &k.secret).unwrap().psk(3, &psk3).unwrap().build_initiator().unwrap();
    let (h, distante) = poignee(&mut f, h, true).unwrap();
    assert_eq!(distante, a.public);
    let empreinte_poignee = h.get_handshake_hash().to_vec();
    let mut c = Canal { flux: f, noise: h.into_transport_mode().unwrap(), distante, pair: NULLE_PART, coupe: Default::default() };
    let alea = [0x5au8; 32];
    c.envoyer(&json!({"nom": "portable", "port": 47831, "version": "0.3.8", "engagement": B64.encode(engagement(&alea))})).unwrap();
    let lui = c.recevoir().unwrap();
    // Ce que la 0.3.8 lit : nom, port, engagement. Le champ « genre » en plus ne la gêne pas.
    assert_eq!((lui["nom"].as_str(), lui["genre"].as_str()), (Some("pc-a"), Some("ordinateur")));
    let son_engagement: [u8; 32] = B64.decode(lui["engagement"].as_str().unwrap()).unwrap().try_into().unwrap();
    c.envoyer(&json!({"alea": B64.encode(alea)})).unwrap();
    let son_alea: [u8; 32] = B64.decode(c.recevoir().unwrap()["alea"].as_str().unwrap()).unwrap().try_into().unwrap();
    assert_eq!(engagement(&son_alea), son_engagement);
    let secret = secret_de_paire(&alea, &son_alea, &empreinte_poignee);
    let Etat::Verifier { code: vu, nom } = attendre(&a, |e| matches!(e, Etat::Verifier { .. })) else { panic!("vérification attendue") };
    assert_eq!(nom, "portable");
    assert_eq!(vu, verification(&condense(&[b"lkatta-verification", &empreinte_poignee, &alea, &son_alea])));
    a.decider(true);
    c.envoyer(&json!({"ok": true})).unwrap();
    assert_eq!(c.recevoir().unwrap()["ok"], true);
    ta.join().unwrap();
    assert_eq!(a.etat(), Etat::Lie { nom: "portable".into() });
    let lie = a.appareils().pop().unwrap();
    assert_eq!(lie.genre, Genre::Ordinateur, "sans genre annoncé : un ordinateur");
    assert!(lie.adresse.ends_with(":47831"));
    assert_eq!(a.secret_de(&lie), Some(Zeroizing::new(*secret)));
    // Canal, côté qui appelle : octet de mode, ML-KEM, étiquette, Noise XXpsk0.
    let (fa, mut f) = tuyau_memoire();
    let a2 = a.clone();
    let ta = std::thread::spawn(move || a2.servir(fa, NULLE_PART, gerer_essai));
    f.write_all(b"C").unwrap();
    let k = kem_initiateur(&mut f).unwrap();
    ecrire_trame(&mut f, &etiquette(&secret, &k)).unwrap();
    let h = snow::Builder::new(params(NOISE)).local_private_key(&prive).unwrap().prologue(&k.prologue).unwrap().psk(0, &cle_de_session(&secret, &k)).unwrap().build_initiator().unwrap();
    let (h, distante) = poignee(&mut f, h, true).unwrap();
    let mut c = Canal { flux: f, noise: h.into_transport_mode().unwrap(), distante, pair: NULLE_PART, coupe: Default::default() };
    c.envoyer(&json!({"type": "ping"})).unwrap();
    assert_eq!(c.recevoir().unwrap()["echo"]["type"], "ping");
    drop(c);
    ta.join().unwrap();
    let _ = public;
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn genre_absent_ou_inconnu() {
    // Fichier écrit par la 0.3.8 : pas de genre → ordinateur ; réécrit sans le champ.
    let ancien = r#"{"nom": "portable", "cle": "AAAA", "adresse": "100.64.0.11:47830", "ajoute": "2026-12-01T10:00:00+03:00"}"#;
    let a: Appareil = serde_json::from_str(ancien).unwrap();
    assert_eq!(a.genre, Genre::Ordinateur);
    assert!(!serde_json::to_string(&a).unwrap().contains("genre"));
    let t: Appareil = serde_json::from_str(&ancien.replace("}", r#", "genre": "telephone"}"#)).unwrap();
    assert_eq!(t.genre, Genre::Telephone);
    assert!(serde_json::to_string(&t).unwrap().contains(r#""genre":"telephone""#));
    // Un genre d'une version future ne casse pas la lecture et n'est jamais un ordinateur.
    let f: Appareil = serde_json::from_str(&ancien.replace("}", r#", "genre": "montre"}"#)).unwrap();
    assert!(f.genre == Genre::Autre && !f.genre.ordinateur());
    assert_eq!(Genre::annonce(&serde_json::Value::Null), Genre::Ordinateur);
    assert_eq!(Genre::annonce(&json!("tablette")), Genre::Tablette);
    assert_eq!(Genre::annonce(&json!("montre")), Genre::Autre);
    assert_eq!(Genre::annonce(&json!(3)), Genre::Autre);
    assert_eq!(json!(Genre::Ordinateur), json!("ordinateur"));
}

/// Rangement d'essai en mémoire (jamais le trousseau).
#[derive(Default)]
struct CoffreMemoire(Mutex<Option<(Vec<u8>, Option<[u8; 32]>)>>, Mutex<u32>);

impl Coffre for CoffreMemoire {
    fn lire(&self) -> Option<(Zeroizing<Vec<u8>>, Option<Zeroizing<[u8; 32]>>)> {
        self.0.lock().unwrap().clone().map(|(p, c)| (Zeroizing::new(p), c.map(Zeroizing::new)))
    }

    fn ecrire(&self, prive: &[u8], coffre: &[u8; 32]) -> Result<(), String> {
        *self.0.lock().unwrap() = Some((prive.to_vec(), Some(*coffre)));
        *self.1.lock().unwrap() += 1;
        Ok(())
    }

    fn effacer(&self) {
        *self.0.lock().unwrap() = None;
    }
}

#[test]
fn identite_creee_puis_relue() {
    let c = CoffreMemoire::default();
    let i = identite(&c).unwrap();
    assert_eq!(publique_de(&i.prive), Some(i.public.clone()));
    // Relue telle quelle, sans rien réécrire.
    let j = identite(&c).unwrap();
    assert_eq!((&j.prive, &j.public, &j.coffre), (&i.prive, &i.public, &i.coffre));
    assert_eq!(*c.1.lock().unwrap(), 1);
    // Identité d'avant le coffre : il est ajouté, la clé privée ne change pas.
    c.0.lock().unwrap().as_mut().unwrap().1 = None;
    let k = identite(&c).unwrap();
    assert_eq!(k.prive, i.prive);
    assert_ne!(k.coffre, i.coffre);
    assert_eq!(identite(&c).unwrap().coffre, k.coffre);
    // Clé privée illisible, ou identité effacée : une identité neuve.
    c.0.lock().unwrap().as_mut().unwrap().0.truncate(5);
    assert_ne!(identite(&c).unwrap().public, i.public);
    c.effacer();
    assert!(c.lire().is_none());
    assert_eq!(identite(&c).unwrap().prive.len(), 32);
}
