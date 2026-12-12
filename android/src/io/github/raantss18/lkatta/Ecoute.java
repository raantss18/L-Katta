package io.github.raantss18.lkatta;

import android.app.Notification;
import android.content.pm.ApplicationInfo;
import android.os.Bundle;
import android.service.notification.NotificationListenerService;
import android.service.notification.StatusBarNotification;

/**
 * Notifications de cet appareil, triées par le maki (bloc A4, docs/ANDROID.md ; tri dans
 * apps/lkatta-android/src/ecoute.rs). Android ne lance ce service que si la personne a donné
 * à L Katta « l'accès aux notifications » ; elle le retire au même endroit. Rien n'est envoyé
 * ailleurs : Rust trie et garde, sur l'appareil seulement.
 */
public final class Ecoute extends NotificationListenerService {

    @Override
    public void onListenerConnected() {
        super.onListenerConnected();
        // Android peut lancer ce service sans que l'app soit ouverte : Rust démarre ici.
        Hote.Outils.initialiser(this);
        Natif.ecoute(true);
    }

    @Override
    public void onListenerDisconnected() {
        Natif.ecoute(false);
        super.onListenerDisconnected();
    }

    @Override
    public void onNotificationPosted(StatusBarNotification sbn) {
        if (sbn == null || getPackageName().equals(sbn.getPackageName())) {
            return;
        }
        Notification n = sbn.getNotification();
        if (n == null) {
            return;
        }
        // En cours (musique, téléchargement, service au premier plan), résumé de groupe ou
        // notification que l'appli veut secrète : rien à trier.
        int sans = Notification.FLAG_ONGOING_EVENT | Notification.FLAG_FOREGROUND_SERVICE | Notification.FLAG_GROUP_SUMMARY;
        if ((n.flags & sans) != 0 || n.visibility == Notification.VISIBILITY_SECRET) {
            return;
        }
        Bundle x = n.extras;
        if (x == null) {
            return;
        }
        String titre = texte(x.getCharSequence(Notification.EXTRA_TITLE));
        String corps = texte(x.getCharSequence(Notification.EXTRA_BIG_TEXT));
        if (corps.isEmpty()) {
            corps = texte(x.getCharSequence(Notification.EXTRA_TEXT));
        }
        if (titre.isEmpty() && corps.isEmpty()) {
            return;
        }
        String categorie = n.category == null ? "" : n.category;
        try {
            Natif.notification(sbn.getPackageName(), nomDe(sbn.getPackageName(), x), titre, corps, categorie);
        } catch (Throwable e) {
            // Rust pas encore prêt : cette notification n'est pas triée, les suivantes le seront.
        }
    }

    /** Nom de l'appli qui a posté la notification (sans demander à voir toutes les applis). */
    private String nomDe(String paquet, Bundle x) {
        try {
            ApplicationInfo a = x.getParcelable("android.appInfo");
            if (a != null) {
                CharSequence l = a.loadLabel(getPackageManager());
                if (l != null && l.length() > 0) {
                    return l.toString();
                }
            }
        } catch (Throwable e) {
            // Sans nom lisible : le paquet.
        }
        return paquet;
    }

    private static String texte(CharSequence c) {
        return c == null ? "" : c.toString().trim();
    }
}
