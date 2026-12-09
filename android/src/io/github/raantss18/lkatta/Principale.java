package io.github.raantss18.lkatta;

import android.app.Activity;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.WindowInsets;
import android.widget.FrameLayout;

/** L'app : la bulle du bureau en plein écran (le maki flottant au bord arrive à l'étape 6b-2). */
public final class Principale extends Activity {
    private BulleVue vue;

    @Override
    protected void onCreate(Bundle etat) {
        super.onCreate(etat);
        FrameLayout racine = new FrameLayout(this);
        vue = new BulleVue(this);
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

    static boolean sombre(Configuration c) {
        return (c.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        vue.theme(sombre(c));
    }

    @Override
    protected void onPause() {
        super.onPause();
        vue.sauver();
    }

    @Override
    public void onBackPressed() {
        if (!vue.retour()) {
            super.onBackPressed();
        }
    }
}
