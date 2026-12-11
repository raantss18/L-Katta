package io.github.raantss18.lkatta;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.view.View;

import java.util.Locale;

/**
 * Ce qui accueille la bulle : l'activité (plein écran) ou le service du maki flottant.
 * La bulle (BulleVue) lui passe ce que la partie Rust demande.
 */
interface Hote {
    /** Juste avant de donner sa taille à Rust : la disposition de la bulle. */
    void disposer(View vue);

    void fermer();

    void ouvrir(String adresse);

    /** Trombone : le sélecteur de fichiers d'Android. */
    void choisir();

    /** Le réglage « maki flottant » vient de changer. */
    void flottant(boolean oui);

    /** La langue de L Katta vient de changer : refaire les textes de la coquille. */
    void langue();

    /** Outils communs. */
    final class Outils {
        private Outils() {}

        static boolean superposition(Context c) {
            return Settings.canDrawOverlays(c);
        }

        /** Page d'Android : « afficher par-dessus les autres applis » pour L Katta. */
        static void pageSuperposition(Context c) {
            Intent i = new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:" + c.getPackageName()));
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            try {
                c.startActivity(i);
            } catch (Exception e) {
                // Appareil sans cette page : rien à faire.
            }
        }

        static void ouvrir(Context c, String adresse) {
            Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse(adresse));
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            try {
                c.startActivity(i);
            } catch (Exception e) {
                // Aucune app pour cette adresse : rien à faire.
            }
        }

        static void choisir(Context c, boolean rouvrir) {
            Intent i = new Intent(c, Choix.class).putExtra(Choix.ROUVRIR, rouvrir);
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            c.startActivity(i);
        }

        static void lancerFlottant(Context c, boolean ouvrir) {
            Intent i = new Intent(c, Flottant.class).setAction(ouvrir ? Flottant.OUVRIR : Flottant.MONTRER);
            if (Build.VERSION.SDK_INT >= 26) {
                c.startForegroundService(i);
            } else {
                c.startService(i);
            }
        }

        static void initialiser(Context c) {
            boolean sombre = Principale.sombre(c.getResources().getConfiguration());
            Natif.initialiser(c.getFilesDir().getAbsolutePath(), Locale.getDefault().getLanguage(), c.getResources().getDisplayMetrics().density, sombre);
            Identite.charger(c);
            Releve.lancer(c);
        }

        /**
         * Texte de la coquille dans la langue choisie dans les réglages (sinon celle d'Android) ;
         * les autres sont traduits côté Rust. Appeler après `initialiser`.
         */
        static String t(String fr, String en) {
            String l;
            try {
                l = Natif.langue();
            } catch (Throwable e) {
                l = Locale.getDefault().getLanguage();
            }
            return "fr".equals(l) ? fr : en;
        }
    }
}
