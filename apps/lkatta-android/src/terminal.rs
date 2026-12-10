//! Terminal de la bulle d'un ordinateur lié, suivi sur Android (docs/LIAISON.md, `terminal`).
//!
//! Un fil interroge l'ordinateur toutes les 120 à 500 ms (`{"type": "terminal", "lu": …}`) et
//! reçoit la suite du journal de la commande ; l'émulation commune (`lkatta_bulle::emule`)
//! en fait la carte du terminal. Ce qu'on y tape (une réponse, un mot de passe sudo) part
//! avec la demande suivante et n'est jamais gardé ici.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use lkatta_bulle::emule::{Emulation, question};
use lkatta_bulle::terminal::{Case, Question, Terminal};
use serde_json::json;
use zeroize::Zeroizing;

/// Ce que le fil réseau et la bulle se passent.
#[derive(Default)]
struct Echange {
    /// Octets reçus, pas encore donnés à l'émulation.
    recus: Vec<u8>,
    /// Touches à envoyer (effacées après l'envoi).
    touches: Zeroizing<Vec<u8>>,
    /// La commande attend un mot de passe (écho coupé là-bas).
    mdp: bool,
    /// Code de sortie (`Some(-1)` : liaison coupée).
    code: Option<i32>,
    /// La bulle a fermé la carte : le fil s'arrête.
    ferme: bool,
    /// Erreur avant le premier écran (refus, aucune commande…).
    erreur: Option<String>,
    /// Le premier écran est arrivé.
    pret: bool,
    /// Commande lancée là-bas (avec le premier écran).
    titre: Option<String>,
}

/// La carte du terminal d'un ordinateur lié.
pub struct Distant {
    pub nom: String,
    titre: String,
    echange: Arc<Mutex<Echange>>,
    emu: Emulation,
    debut_vu: bool,
    code: Option<i32>,
    mdp: bool,
    pub focus: bool,
    pub reduite: bool,
    /// Touches tapées pendant que le mot de passe est demandé (des points, jamais le texte).
    points: usize,
    change: u64,
}

impl Drop for Distant {
    fn drop(&mut self) {
        self.echange.lock().unwrap_or_else(|e| e.into_inner()).ferme = true;
    }
}

impl Distant {
    /// Commence à suivre le terminal de `nom`. `attendre` : une commande va y être lancée
    /// (30 s au plus pour qu'elle tourne) ; sinon la dernière commande, même finie.
    pub fn suivre(nom: &str, attendre: bool, cols: usize, lignes: usize) -> Distant {
        let echange = Arc::new(Mutex::new(Echange::default()));
        let (e, n) = (echange.clone(), nom.to_string());
        std::thread::spawn(move || {
            if let Err(err) = recopier(&n, attendre, &e) {
                let mut g = e.lock().unwrap_or_else(|x| x.into_inner());
                if g.pret {
                    g.code.get_or_insert(-1);
                } else {
                    g.erreur = Some(err);
                }
            }
        });
        Distant::avec(nom, echange, cols, lignes)
    }

    fn avec(nom: &str, echange: Arc<Mutex<Echange>>, cols: usize, lignes: usize) -> Distant {
        Distant {
            nom: nom.to_string(),
            titre: t!("Terminal de « {} »…", nom).into(),
            echange,
            emu: Emulation::new(cols.clamp(20, 200), lignes.clamp(4, 80)),
            debut_vu: false,
            code: None,
            mdp: false,
            focus: true,
            reduite: false,
            points: 0,
            change: 0,
        }
    }

    /// Relève ce que le fil a reçu. `Err` : le terminal n'a pas pu s'afficher (la carte se ferme).
    pub fn lire(&mut self) -> Result<bool, String> {
        let (recus, code, mdp, titre) = {
            let mut g = self.echange.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(e) = g.erreur.take() {
                return Err(e);
            }
            (std::mem::take(&mut g.recus), g.code, g.mdp, g.titre.take())
        };
        let mut change = false;
        if let Some(t) = titre {
            self.titre = t!("{} (sur « {} »)", t, self.nom);
            change = true;
        }
        if !recus.is_empty() {
            let mut b: &[u8] = &recus;
            if !self.debut_vu {
                // En-tête de `script` sur l'ordinateur (le premier morceau l'a toujours entier).
                if b.starts_with(b"Script started") {
                    b = b.iter().position(|&c| c == b'\n').map_or(&[][..], |i| &b[i + 1..]);
                }
                self.debut_vu = true;
            }
            let fin = b.windows(15).position(|w| w == b"\nScript done on").map_or(b.len(), |i| i + 1);
            self.emu.avancer(&b[..fin]);
            change = true;
        }
        if code != self.code {
            self.code = code;
            change = true;
        }
        let mdp = mdp && self.code.is_none();
        if mdp != self.mdp {
            self.mdp = mdp;
            self.points = 0;
            change = true;
        }
        if change {
            self.change = self.change.wrapping_add(1);
        }
        Ok(change)
    }

    pub fn redimensionner(&mut self, cols: usize, lignes: usize) {
        let (cols, lignes) = (cols.clamp(20, 200), lignes.clamp(4, 80));
        if (cols, lignes) != (self.emu.cols, self.emu.lignes) {
            self.emu.redimensionner(cols, lignes);
            self.change = self.change.wrapping_add(1);
        }
    }

    /// Touches pour la commande là-bas (parties avec la demande suivante, jamais gardées).
    pub fn envoyer(&mut self, octets: &[u8]) {
        if self.code.is_some() {
            return;
        }
        self.echange.lock().unwrap_or_else(|e| e.into_inner()).touches.extend_from_slice(octets);
        if self.mdp {
            for &b in octets {
                match b {
                    b'\r' | b'\n' | 3 | 21 => self.points = 0,
                    127 | 8 => self.points = self.points.saturating_sub(1),
                    0x80..=0xBF => {}
                    _ => self.points += 1,
                }
            }
        }
        self.emu.en_bas();
        self.change = self.change.wrapping_add(1);
    }

    pub fn defiler(&mut self, lignes: i32) {
        self.emu.defiler(lignes);
        self.change = self.change.wrapping_add(1);
    }

    /// Texte visible, pour « Copier ».
    pub fn texte(&self) -> String {
        self.emu.texte_visible()
    }
}

/// Fil réseau : premier écran (en attendant qu'une commande tourne si `attendre`), puis la suite
/// jusqu'à la fin de la commande ou la fermeture de la carte.
fn recopier(nom: &str, attendre: bool, e: &Arc<Mutex<Echange>>) -> Result<(), String> {
    let l = crate::liaison::locale()?;
    let a = l.appareils().into_iter().find(|a| a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
    let tr = |x: lkatta_liaison::Erreur| lkatta_coeur::distant::traduire(&x);
    let mut c = l.connecter(&a).map_err(tr)?;
    c.delai(Some(Duration::from_secs(15)));
    let debut = Instant::now();
    let mut r = loop {
        c.envoyer(&json!({"type": "terminal", "lu": 0})).map_err(tr)?;
        let r = c.recevoir().map_err(tr)?;
        match r["type"].as_str() {
            Some("refus") => return Err(t!("« {} » ne partage pas le terminal de sa bulle (Réglages → Appareils, là-bas).", a.nom).into()),
            Some("terminal") if r["aucun"] != true && (!attendre || r["vivante"] == true) => break r,
            Some("terminal") if attendre && debut.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(700)),
            Some("terminal") => return Err(t!("Aucune commande dans le terminal de « {} ».", a.nom).into()),
            _ => return Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", a.nom).into()),
        }
    };
    l.noter(&format!("terminal de {} suivi", a.nom));
    let id = r["id"].as_str().unwrap_or("").to_string();
    {
        let mut g = e.lock().unwrap_or_else(|x| x.into_inner());
        g.titre = Some(r["titre"].as_str().unwrap_or("").to_string());
        g.pret = true;
    }
    loop {
        let touches = {
            let mut g = e.lock().unwrap_or_else(|x| x.into_inner());
            if let Some(o) = r["octets"].as_str().and_then(|o| B64.decode(o).ok()) {
                g.recus.extend_from_slice(&o);
            }
            g.mdp = r["mdp"] == true;
            if r["vivante"] != true {
                g.code = Some(r["code"].as_i64().map_or(-1, |c| c as i32));
                return Ok(());
            }
            if g.ferme {
                return Ok(());
            }
            std::mem::take(&mut g.touches)
        };
        // Plus vite quand ça bouge.
        let calme = touches.is_empty() && r["octets"].as_str().is_none_or(str::is_empty);
        std::thread::sleep(Duration::from_millis(if calme { 500 } else { 120 }));
        let mut q = json!({"type": "terminal", "id": id, "lu": r["lu"].as_u64().unwrap_or(0)});
        if !touches.is_empty() {
            q["touches"] = json!(Zeroizing::new(B64.encode(&*touches)).as_str());
        }
        c.envoyer(&q).map_err(tr)?;
        drop(q);
        r = c.recevoir().map_err(tr)?;
        if r["type"] != "terminal" || r["aucun"] == true {
            return Err(t!("« {} » ne répond plus.", a.nom).into());
        }
    }
}

impl Terminal for Distant {
    fn titre(&self) -> &str {
        &self.titre
    }
    fn code(&self) -> Option<i32> {
        self.code
    }
    fn cols(&self) -> usize {
        self.emu.cols
    }
    fn lignes(&self) -> usize {
        self.emu.lignes
    }
    fn focus(&self) -> bool {
        self.focus
    }
    fn reduite(&self) -> bool {
        self.reduite
    }
    fn points(&self) -> usize {
        self.points
    }
    fn change(&self) -> u64 {
        self.change
    }
    fn en_cours(&self) -> bool {
        self.code.is_none()
    }
    fn mot_de_passe(&self) -> bool {
        self.mdp
    }
    fn question(&self) -> Option<Question> {
        if self.code.is_some() || self.mdp {
            return None;
        }
        question(&self.emu.ligne_curseur())
    }
    fn defilee(&self) -> bool {
        self.emu.defilee()
    }
    fn ecran(&self) -> (Vec<Vec<Case>>, Option<(usize, usize)>) {
        self.emu.ecran(self.code.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le journal recopié devient l'écran : en-tête de `script` retiré, couleurs, question
    /// fermée ; le mot de passe ne s'affiche qu'en points et les touches partent puis s'effacent.
    #[test]
    fn journal_recopie_et_touches() {
        let e = Arc::new(Mutex::new(Echange::default()));
        let mut d = Distant::avec("pc", e.clone(), 40, 6);
        {
            let mut g = e.lock().unwrap();
            g.titre = Some("paru -Syu".into());
            g.recus = b"Script started on x\n\x1b[32mok\x1b[0m\r\n:: Continuer ? [O/n] ".to_vec();
        }
        assert_eq!(d.lire(), Ok(true));
        assert_eq!(Terminal::titre(&d), "paru -Syu (sur « pc »)");
        let (l, cur) = Terminal::ecran(&d);
        assert_eq!((l[0][0].c, l[0][0].fg), ('o', lkatta_bulle::terminal::Teinte::Ansi(2)));
        assert_eq!(cur.map(|c| c.0), Some(1));
        assert_eq!(Terminal::question(&d).map(|q| q.oui), Some("o".into()));
        d.envoyer(b"o\r");
        assert_eq!(&e.lock().unwrap().touches[..], b"o\r");

        e.lock().unwrap().mdp = true;
        d.lire().unwrap();
        assert!(Terminal::mot_de_passe(&d) && Terminal::question(&d).is_none());
        d.envoyer(b"abc");
        assert_eq!(Terminal::points(&d), 3);

        e.lock().unwrap().code = Some(0);
        d.lire().unwrap();
        assert!(!Terminal::en_cours(&d) && !Terminal::mot_de_passe(&d));
        drop(d);
        assert!(e.lock().unwrap().ferme, "fermer la carte arrête le fil");
    }
}
