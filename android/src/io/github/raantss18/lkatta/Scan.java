package io.github.raantss18.lkatta;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.ImageFormat;
import android.hardware.camera2.CameraAccessException;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CaptureRequest;
import android.hardware.camera2.params.StreamConfigurationMap;
import android.media.Image;
import android.media.ImageReader;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Size;
import android.view.Gravity;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Lecture du code QR que montre l'ordinateur (« Montrer un code ici »), par l'appareil photo
 * (Camera2 d'Android, aucune bibliothèque ajoutée). Chaque image passe en niveaux de gris à
 * Rust (`Natif.qr`, décodeur rqrr) ; seul un code d'appairage de L Katta est accepté, puis
 * rendu par `Natif.qrLu`. Rien n'est enregistré : les images ne quittent pas la mémoire.
 * La permission « Appareil photo » est demandée ici, la première fois seulement.
 */
public final class Scan extends Activity implements SurfaceHolder.Callback {
    static final String ROUVRIR = "rouvrir";
    /** Taille visée pour l'analyse : assez pour un code à un mètre, assez petite pour aller vite. */
    private static final int LARGEUR = 1280, HAUTEUR = 720;

    private SurfaceView vue;
    private TextView consigne;
    private HandlerThread fil;
    private Handler h;
    private CameraDevice camera;
    private CameraCaptureSession session;
    private ImageReader lecteur;
    private Size taille;
    private boolean surface, rouvert;
    private volatile boolean fini;
    private byte[] gris;

    @Override
    protected void onCreate(Bundle etat) {
        super.onCreate(etat);
        Hote.Outils.initialiser(this);
        FrameLayout racine = new FrameLayout(this);
        racine.setBackgroundColor(Color.BLACK);
        vue = new SurfaceView(this);
        vue.getHolder().addCallback(this);
        racine.addView(vue, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT, Gravity.CENTER));

        LinearLayout bas = new LinearLayout(this);
        bas.setOrientation(LinearLayout.VERTICAL);
        bas.setGravity(Gravity.CENTER_HORIZONTAL);
        bas.setBackgroundColor(0xB0000000);
        int m = (int) (16 * getResources().getDisplayMetrics().density);
        bas.setPadding(m, m, m, m);
        consigne = new TextView(this);
        consigne.setTextColor(Color.WHITE);
        consigne.setTextSize(17);
        consigne.setGravity(Gravity.CENTER);
        consigne.setText(Hote.Outils.t("Vise le code QR affiché par l'ordinateur.", "Point at the QR code shown by the computer."));
        bas.addView(consigne);
        Button annuler = new Button(this);
        annuler.setText(Hote.Outils.t("Annuler", "Cancel"));
        annuler.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                finir(null);
            }
        });
        bas.addView(annuler);
        racine.addView(bas, new FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM));
        setContentView(racine);

        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.CAMERA}, 1);
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] resultats) {
        if (resultats.length == 0 || resultats[0] != PackageManager.PERMISSION_GRANTED) {
            consigne.setText(Hote.Outils.t(
                    "Sans l'appareil photo, tape plutôt l'adresse et le code de l'ordinateur.",
                    "Without the camera, type the computer's address and code instead."));
            return;
        }
        demarrer();
    }

    @Override
    protected void onResume() {
        super.onResume();
        demarrer();
    }

    @Override
    protected void onPause() {
        arreter();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        arreter();
        rouvrir();
        super.onDestroy();
    }

    @Override
    public void surfaceCreated(SurfaceHolder s) {
        surface = true;
        demarrer();
    }

    @Override
    public void surfaceChanged(SurfaceHolder s, int format, int l, int ht) {}

    @Override
    public void surfaceDestroyed(SurfaceHolder s) {
        surface = false;
        arreter();
    }

    /** Ouvre l'appareil photo de dos quand tout est prêt (permission, surface, activité visible). */
    private void demarrer() {
        if (camera != null || fini || !surface || checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return;
        }
        CameraManager cm = (CameraManager) getSystemService(Context.CAMERA_SERVICE);
        try {
            String id = choisirCamera(cm);
            if (id == null) {
                consigne.setText(Hote.Outils.t("Aucun appareil photo ici : tape l'adresse et le code.", "No camera here: type the address and code."));
                return;
            }
            CameraCharacteristics car = cm.getCameraCharacteristics(id);
            StreamConfigurationMap carte = car.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP);
            taille = choisirTaille(carte);
            Integer o = car.get(CameraCharacteristics.SENSOR_ORIENTATION);
            ajuster(o == null ? 0 : o);
            vue.getHolder().setFixedSize(taille.getWidth(), taille.getHeight());
            fil = new HandlerThread("lkatta-scan");
            fil.start();
            h = new Handler(fil.getLooper());
            lecteur = ImageReader.newInstance(taille.getWidth(), taille.getHeight(), ImageFormat.YUV_420_888, 2);
            lecteur.setOnImageAvailableListener(new ImageReader.OnImageAvailableListener() {
                @Override
                public void onImageAvailable(ImageReader r) {
                    analyser(r);
                }
            }, h);
            cm.openCamera(id, new CameraDevice.StateCallback() {
                @Override
                public void onOpened(CameraDevice c) {
                    camera = c;
                    session(c);
                }

                @Override
                public void onDisconnected(CameraDevice c) {
                    c.close();
                    camera = null;
                }

                @Override
                public void onError(CameraDevice c, int erreur) {
                    c.close();
                    camera = null;
                }
            }, h);
        } catch (CameraAccessException | SecurityException | IllegalArgumentException e) {
            consigne.setText(Hote.Outils.t("L'appareil photo n'a pas pu s'ouvrir : tape l'adresse et le code.", "The camera could not open: type the address and code."));
        }
    }

    private static String choisirCamera(CameraManager cm) throws CameraAccessException {
        String premier = null;
        for (String id : cm.getCameraIdList()) {
            Integer face = cm.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING);
            if (face != null && face == CameraCharacteristics.LENS_FACING_BACK) {
                return id;
            }
            if (premier == null) {
                premier = id;
            }
        }
        return premier;
    }

    /** La taille offerte à la fois à l'aperçu et à l'analyse, la plus proche de 1280 × 720. */
    private static Size choisirTaille(StreamConfigurationMap carte) {
        if (carte == null) {
            return new Size(640, 480);
        }
        List<Size> apercu = Arrays.asList(carte.getOutputSizes(SurfaceHolder.class));
        Size mieux = null;
        long ecart = Long.MAX_VALUE;
        for (Size s : carte.getOutputSizes(ImageFormat.YUV_420_888)) {
            if (!apercu.contains(s) || s.getWidth() * s.getHeight() > 1920 * 1080) {
                continue;
            }
            long e = Math.abs((long) s.getWidth() * s.getHeight() - (long) LARGEUR * HAUTEUR);
            if (e < ecart) {
                ecart = e;
                mieux = s;
            }
        }
        return mieux != null ? mieux : new Size(640, 480);
    }

    /** Garde les proportions de l'image (sinon le code paraît étiré) selon le sens de l'écran. */
    private void ajuster(int orientation) {
        int rotation = getWindowManager().getDefaultDisplay().getRotation() * 90;
        boolean tourne = ((orientation - rotation + 360) % 180) != 0;
        final float rapport = tourne ? (float) taille.getHeight() / taille.getWidth() : (float) taille.getWidth() / taille.getHeight();
        final View parent = (View) vue.getParent();
        parent.post(new Runnable() {
            @Override
            public void run() {
                int pl = parent.getWidth(), ph = parent.getHeight();
                if (pl == 0 || ph == 0) {
                    return;
                }
                int l = pl, ht = Math.round(pl / rapport);
                if (ht > ph) {
                    ht = ph;
                    l = Math.round(ph * rapport);
                }
                vue.setLayoutParams(new FrameLayout.LayoutParams(l, ht, Gravity.CENTER));
            }
        });
    }

    @SuppressWarnings("deprecation")
    private void session(final CameraDevice c) {
        final Surface ecran = vue.getHolder().getSurface();
        List<Surface> cibles = new ArrayList<Surface>();
        cibles.add(ecran);
        cibles.add(lecteur.getSurface());
        try {
            c.createCaptureSession(cibles, new CameraCaptureSession.StateCallback() {
                @Override
                public void onConfigured(CameraCaptureSession s) {
                    if (camera == null) {
                        s.close();
                        return;
                    }
                    session = s;
                    try {
                        CaptureRequest.Builder b = c.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW);
                        b.addTarget(ecran);
                        b.addTarget(lecteur.getSurface());
                        b.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE);
                        s.setRepeatingRequest(b.build(), null, h);
                    } catch (CameraAccessException | IllegalStateException e) {
                        // Appareil fermé entre-temps.
                    }
                }

                @Override
                public void onConfigureFailed(CameraCaptureSession s) {}
            }, h);
        } catch (CameraAccessException | IllegalStateException e) {
            // Appareil fermé entre-temps.
        }
    }

    /** Dans le fil de l'appareil photo : la dernière image seulement (les autres sont sautées). */
    private void analyser(ImageReader r) {
        Image im;
        try {
            im = r.acquireLatestImage();
        } catch (IllegalStateException e) {
            return;
        }
        if (im == null) {
            return;
        }
        String texte = null;
        try {
            if (fini) {
                return;
            }
            Image.Plane y = im.getPlanes()[0];
            ByteBuffer b = y.getBuffer();
            if (gris == null || gris.length != b.remaining()) {
                gris = new byte[b.remaining()];
            }
            b.get(gris);
            texte = Natif.qr(gris, im.getWidth(), im.getHeight(), y.getRowStride());
        } finally {
            im.close();
        }
        if (texte != null) {
            fini = true;
            final String t = texte;
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    finir(t);
                }
            });
        }
    }

    private void arreter() {
        if (session != null) {
            session.close();
            session = null;
        }
        if (camera != null) {
            camera.close();
            camera = null;
        }
        if (lecteur != null) {
            lecteur.close();
            lecteur = null;
        }
        if (fil != null) {
            fil.quitSafely();
            fil = null;
        }
    }

    private void finir(String texte) {
        fini = true;
        arreter();
        if (texte != null) {
            Natif.qrLu(texte);
            BulleVue.reveiller();
        }
        rouvrir();
        finish();
    }

    /** Venue de la bulle flottante : elle se rouvre, une seule fois. */
    private void rouvrir() {
        if (!rouvert && getIntent().getBooleanExtra(ROUVRIR, false)) {
            rouvert = true;
            Hote.Outils.lancerFlottant(this, true);
        }
    }
}
