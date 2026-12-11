//! Lecture du code QR de l'ordinateur par l'appareil photo (étape 6c-2b).
//!
//! Java (`Scan.java`) passe chaque image de l'appareil photo en niveaux de gris (le plan Y) ;
//! le décodeur `rqrr` (Rust, sans bibliothèque de Google) y cherche les codes. Seul un code
//! d'appairage de L Katta (`lkatta://lier?…`, lu par `lkatta_liaison::lire_qr`) est rendu :
//! tout autre code QR est ignoré, jamais ouvert.

/// Plus grand côté examiné : au-delà, l'image est réduite (le code de l'ordinateur reste lisible
/// et l'analyse tient dans le temps d'une image, même sur une petite tablette).
const COTE_MAX: usize = 960;

/// Cherche un code d'appairage dans une image en niveaux de gris : `larg` × `haut` pixels, une
/// ligne tous les `pas` octets (le « row stride » d'Android). Rend le texte du code, ou rien.
pub fn lire(gris: &[u8], larg: usize, haut: usize, pas: usize) -> Option<String> {
    if larg < 21 || haut < 21 || pas < larg || gris.len() < pas * (haut - 1) + larg {
        return None;
    }
    let f = larg.max(haut).div_ceil(COTE_MAX).max(1);
    let (l, h) = (larg / f, haut / f);
    let mut img = rqrr::PreparedImage::prepare_from_greyscale(l, h, |x, y| gris[y * f * pas + x * f]);
    img.detect_grids()
        .into_iter()
        .filter_map(|g| g.decode().ok().map(|(_, t)| t))
        .find(|t| lkatta_liaison::lire_qr(t).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Image en gris d'un code QR : `taille` pixels par module, marge blanche de 4 modules,
    /// posée sur un fond gris de `larg` × `haut`, lignes de `pas` octets.
    fn image(texte: &str, taille: usize, larg: usize, haut: usize, pas: usize) -> Vec<u8> {
        let (n, m) = lkatta_liaison::qr_modules(texte).unwrap();
        let mut g = vec![150u8; pas * haut];
        let cote = (n + 8) * taille;
        let (ox, oy) = ((larg - cote) / 2, (haut - cote) / 2);
        for y in 0..cote {
            for x in 0..cote {
                let (mx, my) = ((x / taille) as isize - 4, (y / taille) as isize - 4);
                let noir = mx >= 0 && my >= 0 && (mx as usize) < n && (my as usize) < n && m[my as usize * n + mx as usize];
                g[(oy + y) * pas + ox + x] = if noir { 20 } else { 235 };
            }
        }
        g
    }

    #[test]
    fn lit_un_code_d_appairage() {
        let t = "lkatta://lier?a=100.64.0.11:47931&c=K7QM2XRA&k=0123456789abcdef";
        let g = image(t, 5, 640, 480, 704);
        assert_eq!(lire(&g, 640, 480, 704).as_deref(), Some(t));
        // Grande image (réduite avant l'analyse).
        let g = image(t, 12, 1920, 1080, 1920);
        assert_eq!(lire(&g, 1920, 1080, 1920).as_deref(), Some(t));
    }

    #[test]
    fn ignore_les_autres_codes_et_les_images_invalides() {
        let g = image("https://exemple.org", 6, 640, 480, 640);
        assert_eq!(lire(&g, 640, 480, 640), None);
        assert_eq!(lire(&[0; 100], 640, 480, 640), None);
        assert_eq!(lire(&vec![128; 640 * 480], 640, 480, 640), None);
    }
}
