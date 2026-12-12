package io.github.raantss18.lkatta;

import android.app.Activity;
import android.content.Intent;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.widget.FrameLayout;

/**
 * L'app ouverte. Si le maki flottant est allumé et permis, elle le lance (bulle ouverte) et
 * s'efface ; sinon elle montre la bulle en plein écran, le maki dessous.
 */
public final class Principale extends Activity implements Hote {
    private BulleVue vue;

    @Override
    protected void onCreate(Bundle etat) {
        super.onCreate(etat);
        Outils.initialiser(this);
        if (versFlottant()) {
            return;
        }
        FrameLayout racine = new FrameLayout(this);
        vue = new BulleVue(this, this, false);
        racine.addView(vue, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        if (Build.VERSION.SDK_INT >= 30) {
            // Bords de l'écran (barres du système) et clavier : la bulle se loge entre eux.
            // Classe anonyme plutôt qu'une lambda : android.jar n'a pas LambdaMetafactory pour javac.
            racine.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override
                public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                    android.graphics.Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.ime() | WindowInsets.Type.displayCutout());
                    v.setPadding(i.left, i.top, i.right, i.bottom);
                    vue.clavierVisible(insets.isVisible(WindowInsets.Type.ime()));
                    return WindowInsets.CONSUMED;
                }
            });
        } else {
            racine.setFitsSystemWindows(true);
        }
        setContentView(racine);
    }

    /** Maki flottant voulu et permis : on le lance, bulle ouverte, et l'activité s'efface. */
    private boolean versFlottant() {
        boolean permis = Outils.superposition(this);
        Natif.superposition(permis);
        Natif.ecoute(Hote.Outils.ecoute(this));
        Natif.fichiers(Hote.Outils.fichiers(this));
        if (Natif.flottant() && permis) {
            Outils.lancerFlottant(this, true);
            finish();
            return true;
        }
        return false;
    }

    static boolean sombre(Configuration c) {
        return (c.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @Override
    protected void onResume() {
        super.onResume();
        // Retour de la page de la permission, ou de la page des fichiers.
        if (!versFlottant() && vue != null) {
            vue.invalidate();
        }
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        if (vue != null) {
            vue.theme(sombre(c));
        }
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (vue != null) {
            vue.sauver();
        }
    }

    @Override
    public void onBackPressed() {
        if (vue == null || !vue.retour()) {
            super.onBackPressed();
        }
    }

    // --- Hote ------------------------------------------------------------------------------

    @Override
    public void disposer(View v) {
        Natif.disposer(false, false, false, 0, 0);
    }

    @Override
    public void fermer() {
        moveTaskToBack(true);
    }

    @Override
    public void ouvrir(String adresse) {
        Outils.ouvrir(this, adresse);
    }

    @Override
    public void choisir(boolean envoi) {
        Outils.choisir(this, false, envoi);
    }

    @Override
    public void dossier() {
        Outils.dossier(this, false);
    }

    @Override
    public void scanner() {
        Outils.scanner(this, false);
    }

    @Override
    public void langue() {
        // Plein écran : aucun texte de la coquille à refaire (le maki flottant a les siens).
    }

    @Override
    public void flottant(boolean oui) {
        if (!oui) {
            stopService(new Intent(this, Flottant.class));
            return;
        }
        // La notification du maki (Android 13 et plus la demande) ; il marche aussi sans.
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission("android.permission.POST_NOTIFICATIONS") != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {"android.permission.POST_NOTIFICATIONS"}, 1);
        }
        if (Outils.superposition(this)) {
            versFlottant();
        } else {
            Outils.pageSuperposition(this);
        }
    }
}
