package io.github.raantss18.lkatta;

import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.os.Build;

import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Mise à jour de l'app (étape 6j). Rust a téléchargé l'APK dans le dossier privé et l'a vérifié
 * (SHA256SUMS signé, SHA-256 du fichier) ; ici il est remis à l'installeur d'Android
 * (PackageInstaller du système, sans bibliothèque). Android demande alors son accord à la
 * personne, et refuse de lui-même un APK signé par une autre clé que celle de l'app installée.
 * Rien ne s'installe en silence.
 */
final class Installation {
    static final String ACTION = "io.github.raantss18.lkatta.INSTALLATION";

    private Installation() {}

    /** Dans un fil à part : la copie vers la session prend quelques secondes. */
    static void lancer(Context c, final String chemin) {
        final Context app = c.getApplicationContext();
        Thread t = new Thread(new Runnable() {
            @Override
            public void run() {
                try {
                    remettre(app, new File(chemin));
                } catch (Exception e) {
                    refus(String.valueOf(e.getMessage()));
                }
            }
        }, "lkatta-installation");
        t.start();
    }

    private static void remettre(Context c, File f) throws Exception {
        PackageInstaller pi = c.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams p = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        p.setAppPackageName(c.getPackageName());
        p.setSize(f.length());
        int id = pi.createSession(p);
        PackageInstaller.Session s = pi.openSession(id);
        try {
            try (InputStream in = new FileInputStream(f); OutputStream out = s.openWrite("lkatta", 0, f.length())) {
                byte[] b = new byte[262144];
                int r;
                while ((r = in.read(b)) > 0) {
                    out.write(b, 0, r);
                }
                s.fsync(out);
            }
            Intent i = new Intent(c, Recu.class).setAction(ACTION);
            int drapeaux = PendingIntent.FLAG_UPDATE_CURRENT;
            if (Build.VERSION.SDK_INT >= 31) {
                // Android y ajoute l'état de l'installation : l'intention doit rester modifiable.
                drapeaux |= PendingIntent.FLAG_MUTABLE;
            }
            s.commit(PendingIntent.getBroadcast(c, id, i, drapeaux).getIntentSender());
        } catch (Exception e) {
            s.abandon();
            throw e;
        } finally {
            s.close();
        }
    }

    private static void refus(String message) {
        Natif.majRefusee(message == null ? "" : message);
        BulleVue.reveiller();
    }

    /** Ce qu'Android répond : demander l'accord de la personne, ou dire pourquoi c'est refusé. */
    public static final class Recu extends BroadcastReceiver {
        @Override
        public void onReceive(Context c, Intent i) {
            if (!ACTION.equals(i.getAction())) {
                return;
            }
            int etat = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
            if (etat == PackageInstaller.STATUS_PENDING_USER_ACTION) {
                Intent accord = i.getParcelableExtra(Intent.EXTRA_INTENT);
                if (accord != null) {
                    try {
                        c.startActivity(accord.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                        return;
                    } catch (Exception e) {
                        // Pas d'écran d'accord possible : dit plus bas.
                    }
                }
                Hote.Outils.initialiser(c);
                refus(Hote.Outils.t("Android n'a pas pu demander ton accord.", "Android could not ask for your consent."));
            } else if (etat != PackageInstaller.STATUS_SUCCESS) {
                Hote.Outils.initialiser(c);
                String m = i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
                refus(etat == PackageInstaller.STATUS_FAILURE_ABORTED
                        ? Hote.Outils.t("installation annulée.", "installation cancelled.")
                        : (m == null ? Hote.Outils.t("Android a refusé l'installation.", "Android refused the installation.") : m));
            }
        }
    }
}
