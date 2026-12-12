package io.github.raantss18.lkatta;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;

/**
 * Notifications des ordinateurs liés (docs/LIAISON.md, `releve` et `veille`). La tablette
 * n'ouvre aucun port : tant que l'app vit (ouverte, ou maki au bord de l'écran), elle garde un
 * canal ouvert avec chaque ordinateur lié, qui lui fait signe dès que quelque chose l'attend ;
 * ce fil va alors le chercher et l'affiche en notification d'Android. Sans canal (ordinateur
 * éteint, ancienne version), il relève toutes les deux minutes. Rien quand aucun n'est lié.
 */
final class Releve {
    private static final long PREMIER_MS = 10_000;
    private static final long PAS_MS = 2 * 60_000;
    private static boolean lance;
    private static int numero = 100;

    private Releve() {}

    /** Lance le fil une seule fois par processus. */
    static synchronized void lancer(Context c) {
        if (lance) {
            return;
        }
        lance = true;
        final Context app = c.getApplicationContext();
        Thread t = new Thread(new Runnable() {
            @Override
            public void run() {
                try {
                    Thread.sleep(PREMIER_MS);
                } catch (InterruptedException e) {
                    return;
                }
                boolean relever = true;
                while (true) {
                    if (!relever) {
                        try {
                            relever = Natif.veille(PAS_MS);
                        } catch (Throwable e) {
                            try {
                                Thread.sleep(PAS_MS);
                            } catch (InterruptedException i) {
                                return;
                            }
                            relever = true;
                        }
                        continue;
                    }
                    relever = false;
                    String s;
                    try {
                        s = Natif.releve();
                    } catch (Throwable e) {
                        continue;
                    }
                    if (s != null && !s.isEmpty()) {
                        montrer(app, s);
                        // La bulle ouverte propose tout de suite ce qui est arrivé.
                        BulleVue.reveiller();
                    }
                }
            }
        }, "lkatta-releve");
        t.setDaemon(true);
        t.start();
    }

    /** « titre\u0002texte » séparés par \u0001 : une notification d'Android chacune. */
    private static void montrer(Context c, String s) {
        NotificationManager nm = (NotificationManager) c.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null) {
            return;
        }
        NotificationChannel canal = new NotificationChannel("ordinateurs", Hote.Outils.t("Ordinateurs liés", "Linked computers"), NotificationManager.IMPORTANCE_DEFAULT);
        nm.createNotificationChannel(canal);
        PendingIntent ouvrir = PendingIntent.getActivity(c, 3, new Intent(c, Principale.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE);
        for (String e : s.split("\u0001")) {
            int i = e.indexOf('\u0002');
            if (i < 0) {
                continue;
            }
            String titre = e.substring(0, i), texte = e.substring(i + 1);
            Notification n = new Notification.Builder(c, "ordinateurs")
                    .setSmallIcon(c.getApplicationInfo().icon)
                    .setContentTitle(titre)
                    .setContentText(texte)
                    .setStyle(new Notification.BigTextStyle().bigText(texte))
                    .setContentIntent(ouvrir)
                    .setAutoCancel(true)
                    .build();
            nm.notify(numero++, n);
        }
    }
}
