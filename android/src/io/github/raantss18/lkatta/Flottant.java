package io.github.raantss18.lkatta;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.content.res.Configuration;
import android.graphics.PixelFormat;
import android.graphics.Point;
import android.media.AudioManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.FrameLayout;

/**
 * Le maki flottant (docs/ANDROID.md) : une petite fenêtre au bord de l'écran, par-dessus les
 * autres applis ; un appui ouvre la bulle (fenêtre transparente sur tout l'écran, la bulle près
 * du maki ou en feuille du bas), un appui ailleurs la referme. Service au premier plan, avec
 * sa notification (« Ranger le maki »), tant que le maki est là.
 */
public final class Flottant extends Service implements Hote {
    static final String OUVRIR = "io.github.raantss18.lkatta.OUVRIR";
    static final String MONTRER = "io.github.raantss18.lkatta.MONTRER";
    static final String RANGER = "io.github.raantss18.lkatta.RANGER";

    private WindowManager wm;
    private MakiVue maki;
    private WindowManager.LayoutParams lpMaki;
    private FrameLayout cadre;
    private BulleVue bulle;
    private boolean ouverte;
    private boolean droite = true;
    private SharedPreferences prefs;
    /** Une autre appli est en plein écran (vidéo, jeu) ; un appel sonne ou est en cours. */
    private boolean pleinEcran, appel;
    private AudioManager audio;
    private AudioManager.OnModeChangedListener ecouteAppel;
    private final Handler fil = new Handler(Looper.getMainLooper());
    private final Runnable veilleAppel = new Runnable() {
        @Override
        public void run() {
            suivreAppel();
            fil.postDelayed(this, 2000);
        }
    };

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        // D'abord la partie Rust : la notification parle la langue choisie dans les réglages.
        Outils.initialiser(this);
        premierPlan();
        wm = (WindowManager) getSystemService(Context.WINDOW_SERVICE);
        prefs = getSharedPreferences("bord", MODE_PRIVATE);
        droite = prefs.getBoolean("droite", true);
        float d = getResources().getDisplayMetrics().density;
        lpMaki = new WindowManager.LayoutParams(
                Math.round(68 * d), Math.round(86 * d),
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.TRANSLUCENT);
        lpMaki.gravity = Gravity.TOP | Gravity.LEFT;
        maki = new MakiVue(this);
        placerMaki(prefs.getFloat("hauteur", 0.62f));
        suivrePleinEcran();
        wm.addView(maki, lpMaki);
        suivreAppels();
    }

    // --- se cacher en plein écran et pendant un appel -----------------------------------------

    /**
     * Plein écran : une vidéo, un jeu ou une photo cache les barres du système. La petite fenêtre
     * du maki reçoit, comme les autres, l'état des barres ; il se cache tant qu'elles le sont.
     */
    @SuppressWarnings("deprecation")
    private void suivrePleinEcran() {
        if (Build.VERSION.SDK_INT >= 30) {
            maki.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override
                public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                    pleinEcran = !insets.isVisible(WindowInsets.Type.statusBars()) && !insets.isVisible(WindowInsets.Type.navigationBars());
                    cacher();
                    return insets;
                }
            });
        } else {
            maki.setOnSystemUiVisibilityChangeListener(new View.OnSystemUiVisibilityChangeListener() {
                @Override
                public void onSystemUiVisibilityChange(int drapeaux) {
                    pleinEcran = (drapeaux & View.SYSTEM_UI_FLAG_FULLSCREEN) != 0;
                    cacher();
                }
            });
        }
    }

    /** Appels (téléphone, WhatsApp, visio) : le mode audio passe en appel ou en sonnerie. */
    private void suivreAppels() {
        audio = (AudioManager) getSystemService(Context.AUDIO_SERVICE);
        if (Build.VERSION.SDK_INT >= 31) {
            ecouteAppel = new AudioManager.OnModeChangedListener() {
                @Override
                public void onModeChanged(int mode) {
                    suivreAppel();
                }
            };
            audio.addOnModeChangedListener(getMainExecutor(), ecouteAppel);
            suivreAppel();
        } else {
            fil.post(veilleAppel);
        }
    }

    private void suivreAppel() {
        int m = audio.getMode();
        boolean a = m == AudioManager.MODE_IN_CALL || m == AudioManager.MODE_IN_COMMUNICATION || m == AudioManager.MODE_RINGTONE
                || (Build.VERSION.SDK_INT >= 33 && m == AudioManager.MODE_CALL_SCREENING)
                || (Build.VERSION.SDK_INT >= 33 && m == AudioManager.MODE_CALL_REDIRECT)
                || (Build.VERSION.SDK_INT >= 33 && m == AudioManager.MODE_COMMUNICATION_REDIRECT);
        if (a != appel) {
            appel = a;
            cacher();
        }
    }

    /** Caché : transparent à l'œil et aux appuis ; la bulle se ferme pendant un appel. */
    private void cacher() {
        boolean cache = pleinEcran || appel;
        if (appel) {
            fermer();
        }
        int drapeaux = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                | (cache ? WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE : 0);
        // Fenêtre transparente plutôt que vue invisible : une fenêtre dont la vue est cachée
        // ne reçoit plus l'état des barres, et le maki ne reviendrait pas.
        float alpha = cache ? 0f : 1f;
        if (lpMaki.flags != drapeaux || lpMaki.alpha != alpha) {
            lpMaki.flags = drapeaux;
            lpMaki.alpha = alpha;
            if (maki.isAttachedToWindow()) {
                wm.updateViewLayout(maki, lpMaki);
            }
        }
    }

    private void premierPlan() {
        Notification n = notification();
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(1, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(1, n);
        }
    }

    /** Canal et notification, dans la langue de L Katta (refaits quand elle change). */
    private Notification notification() {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        NotificationChannel canal = new NotificationChannel("maki", Outils.t("Maki au bord de l'écran", "Maki at the screen edge"), NotificationManager.IMPORTANCE_MIN);
        canal.setShowBadge(false);
        nm.createNotificationChannel(canal);
        int drapeaux = PendingIntent.FLAG_IMMUTABLE;
        PendingIntent ranger = PendingIntent.getService(this, 1, new Intent(this, Flottant.class).setAction(RANGER), drapeaux);
        PendingIntent ouvrir = PendingIntent.getService(this, 2, new Intent(this, Flottant.class).setAction(OUVRIR), drapeaux);
        return new Notification.Builder(this, "maki")
                .setSmallIcon(getApplicationInfo().icon)
                .setContentTitle("L Katta")
                .setContentText(Outils.t("Le maki est au bord de l'écran. Touche-le pour lui parler.", "The maki sits at the screen edge. Tap it to talk."))
                .setContentIntent(ouvrir)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, Outils.t("Ranger le maki", "Put the maki away"), ranger).build())
                .build();
    }

    @Override
    public void langue() {
        NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
        nm.notify(1, notification());
    }

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        String a = i == null ? null : i.getAction();
        if (RANGER.equals(a)) {
            stopSelf();
        } else if (OUVRIR.equals(a)) {
            ouvrir();
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        fil.removeCallbacks(veilleAppel);
        if (ecouteAppel != null) {
            audio.removeOnModeChangedListener(ecouteAppel);
        }
        fermer();
        if (maki != null && maki.isAttachedToWindow()) {
            wm.removeView(maki);
        }
        Natif.sauver();
        super.onDestroy();
    }

    // --- taille de l'écran et place du maki -------------------------------------------------

    private Point ecran() {
        Point p = new Point();
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Rect r = wm.getCurrentWindowMetrics().getBounds();
            p.set(r.width(), r.height());
        } else {
            wm.getDefaultDisplay().getRealSize(p);
        }
        return p;
    }

    /** Le maki contre son bord, à la hauteur `h` (fraction de l'écran), à la taille de la densité. */
    private void placerMaki(float h) {
        float d = getResources().getDisplayMetrics().density;
        lpMaki.width = Math.round(68 * d);
        lpMaki.height = Math.round(86 * d);
        Point e = ecran();
        lpMaki.x = droite ? e.x - lpMaki.width : 0;
        lpMaki.y = Math.round(Math.max(0f, Math.min(1f, h)) * (e.y - lpMaki.height));
    }

    /** Pendant le glisser : le maki suit le doigt. */
    void deplacerMaki(int dx, int dy) {
        Point e = ecran();
        lpMaki.x = Math.max(0, Math.min(e.x - lpMaki.width, lpMaki.x + dx));
        lpMaki.y = Math.max(0, Math.min(e.y - lpMaki.height, lpMaki.y + dy));
        wm.updateViewLayout(maki, lpMaki);
    }

    /** Fin du glisser : il rejoint le bord le plus proche, et s'en souvient. */
    void poserMaki() {
        Point e = ecran();
        droite = lpMaki.x + lpMaki.width / 2 > e.x / 2;
        float h = (float) lpMaki.y / Math.max(1, e.y - lpMaki.height);
        placerMaki(h);
        wm.updateViewLayout(maki, lpMaki);
        prefs.edit().putBoolean("droite", droite).putFloat("hauteur", h).apply();
        maki.invalidate();
    }

    boolean droite() {
        return droite;
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        // Rotation, thème : le maki reste à son bord, à la même hauteur relative.
        placerMaki(prefs.getFloat("hauteur", 0.62f));
        if (maki.isAttachedToWindow()) {
            wm.updateViewLayout(maki, lpMaki);
        }
        if (bulle != null) {
            bulle.theme(Principale.sombre(c));
            bulle.redisposer();
        }
        maki.invalidate();
    }

    // --- la bulle -----------------------------------------------------------------------------

    void basculer() {
        if (ouverte) {
            fermer();
        } else {
            ouvrir();
        }
    }

    private void ouvrir() {
        if (ouverte) {
            return;
        }
        if (cadre == null) {
            cadre = new FrameLayout(this);
            bulle = new BulleVue(this, this, true);
            cadre.addView(bulle, new FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
            if (Build.VERSION.SDK_INT >= 30) {
                cadre.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                    @Override
                    public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                        android.graphics.Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.ime() | WindowInsets.Type.displayCutout());
                        v.setPadding(i.left, i.top, i.right, i.bottom);
                        bulle.clavierVisible(insets.isVisible(WindowInsets.Type.ime()));
                        return WindowInsets.CONSUMED;
                    }
                });
            } else {
                cadre.setFitsSystemWindows(true);
            }
        }
        // Toute la surface de l'écran (transparente) : un appui hors de la bulle la ferme.
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.TRANSLUCENT);
        lp.softInputMode = Build.VERSION.SDK_INT >= 30
                ? WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING | WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN
                : WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE | WindowManager.LayoutParams.SOFT_INPUT_STATE_HIDDEN;
        wm.addView(cadre, lp);
        ouverte = true;
        Natif.superposition(true);
        Natif.ecoute(Hote.Outils.ecoute(this));
        Natif.fichiers(Hote.Outils.fichiers(this));
        Natif.montrer(true);
        bulle.requestFocus();
        bulle.redisposer();
        maki.invalidate();
    }

    @Override
    public void fermer() {
        if (!ouverte) {
            return;
        }
        bulle.montrerClavier(false);
        wm.removeView(cadre);
        ouverte = false;
        Natif.montrer(false);
        maki.invalidate();
    }

    // --- Hote -----------------------------------------------------------------------------------

    @Override
    public void disposer(View v) {
        int[] o = new int[2];
        v.getLocationOnScreen(o);
        boolean telephone = getResources().getConfiguration().smallestScreenWidthDp < 600;
        float y = lpMaki.y + lpMaki.height / 2f - o[1];
        Natif.disposer(true, telephone, droite, y, lpMaki.width);
    }

    @Override
    public void ouvrir(String adresse) {
        fermer();
        Outils.ouvrir(this, adresse);
    }

    @Override
    public void choisir(boolean envoi) {
        // La bulle cacherait le sélecteur : elle se ferme et se rouvre ensuite.
        fermer();
        Outils.choisir(this, true, envoi);
    }

    @Override
    public void dossier() {
        // La bulle cacherait le sélecteur : elle se ferme et se rouvre ensuite.
        fermer();
        Outils.dossier(this, true);
    }

    @Override
    public void scanner() {
        // La bulle cacherait l'appareil photo : elle se ferme et se rouvre ensuite.
        fermer();
        Outils.scanner(this, true);
    }

    @Override
    public void flottant(boolean oui) {
        if (!oui) {
            // Retour à l'app en plein écran.
            fermer();
            startActivity(new Intent(this, Principale.class).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            stopSelf();
        }
    }
}
