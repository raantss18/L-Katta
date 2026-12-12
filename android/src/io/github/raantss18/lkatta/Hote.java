package io.github.raantss18.lkatta;

import android.app.Activity;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.view.View;

import java.io.File;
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

    /** Trombone : le sélecteur de fichiers d'Android (`envoi` : pour un ordinateur lié). */
    void choisir(boolean envoi);

    /** Appareil photo : lire le code QR de l'ordinateur à lier. */
    void scanner();

    /** Section Code : choisir le dossier d'un projet de cette tablette (bloc A5). */
    void dossier();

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

        /** L Katta a-t-il « l'accès aux notifications » (bloc A4) ? */
        static boolean ecoute(Context c) {
            String s = Settings.Secure.getString(c.getContentResolver(), "enabled_notification_listeners");
            return s != null && s.contains(new ComponentName(c, Ecoute.class).flattenToString());
        }

        /** L Katta a-t-il « l'accès à tous les fichiers » (bloc A5) ? */
        static boolean fichiers(Context c) {
            if (Build.VERSION.SDK_INT >= 30) {
                return android.os.Environment.isExternalStorageManager();
            }
            return c.checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) == android.content.pm.PackageManager.PERMISSION_GRANTED;
        }

        static void dossier(Context c, boolean rouvrir) {
            Intent i = new Intent(c, Dossier.class).putExtra(Dossier.ROUVRIR, rouvrir);
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            c.startActivity(i);
        }

        /** Page d'Android : « accès aux notifications », celle de L Katta si Android le permet. */
        static void pageNotifs(Context c) {
            Intent i;
            if (Build.VERSION.SDK_INT >= 30) {
                i = new Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                        .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, new ComponentName(c, Ecoute.class).flattenToString());
            } else {
                i = new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS);
            }
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            try {
                c.startActivity(i);
            } catch (Exception e) {
                try {
                    c.startActivity(new Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                } catch (Exception f) {
                    // Appareil sans cette page : rien à faire.
                }
            }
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

        static void choisir(Context c, boolean rouvrir, boolean envoi) {
            Intent i = new Intent(c, Choix.class).putExtra(Choix.ROUVRIR, rouvrir).putExtra(Choix.ENVOI, envoi);
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            c.startActivity(i);
        }

        static void scanner(Context c, boolean rouvrir) {
            Intent i = new Intent(c, Scan.class).putExtra(Scan.ROUVRIR, rouvrir);
            if (!(c instanceof Activity)) {
                i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            }
            c.startActivity(i);
        }

        /**
         * Range un fichier reçu d'un ordinateur lié (vérifié, dans le dossier privé de l'app)
         * dans Téléchargements › L Katta, puis l'efface d'ici. Dans un fil à part : un gros
         * fichier ne fige pas la bulle. `valeur` : « chemin\u0003appareil ».
         */
        static void ranger(Context c, String valeur) {
            int i = valeur.indexOf('\u0003');
            if (i < 0) {
                return;
            }
            final String chemin = valeur.substring(0, i), de = valeur.substring(i + 1);
            final Context app = c.getApplicationContext();
            Thread t = new Thread(new Runnable() {
                @Override
                public void run() {
                    File f = new File(chemin);
                    String[] r = Rangement.ranger(app, f);
                    f.delete();
                    Natif.range(de, r[0], r[1]);
                    BulleVue.reveiller();
                }
            }, "lkatta-ranger");
            t.start();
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
