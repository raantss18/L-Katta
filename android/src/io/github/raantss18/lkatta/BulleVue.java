package io.github.raantss18.lkatta;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.net.Uri;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

import java.nio.ByteBuffer;
import java.util.Locale;

/**
 * Affiche l'image que la partie Rust dessine (la bulle et le maki) et lui passe les appuis,
 * le glisser et le clavier. Aucune interface Android : tout est dans l'image.
 */
final class BulleVue extends View {
    private Bitmap image;
    private ByteBuffer tampon;
    private boolean demarre;
    private final int seuil;
    private float x0, y0, yPrec;
    private boolean glisse;
    private boolean clavier;

    BulleVue(Context c) {
        super(c);
        setFocusable(true);
        setFocusableInTouchMode(true);
        seuil = ViewConfiguration.get(c).getScaledTouchSlop();
    }

    @Override
    protected void onSizeChanged(int w, int h, int ow, int oh) {
        if (w <= 0 || h <= 0) {
            return;
        }
        image = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        tampon = ByteBuffer.allocateDirect(w * h * 4);
        float densite = getResources().getDisplayMetrics().density;
        if (!demarre) {
            demarre = true;
            boolean sombre = Principale.sombre(getResources().getConfiguration());
            Natif.demarrer(getContext().getFilesDir().getAbsolutePath(), Locale.getDefault().getLanguage(), w, h, densite, sombre);
        } else {
            Natif.taille(w, h, densite);
        }
        invalidate();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (image == null) {
            return;
        }
        tampon.rewind();
        int delai = Natif.dessiner(tampon);
        tampon.rewind();
        image.copyPixelsFromBuffer(tampon);
        canvas.drawBitmap(image, 0, 0, null);
        sorties();
        if (delai == 0) {
            postInvalidateOnAnimation();
        } else if (delai > 0) {
            postInvalidateDelayed(delai);
        }
    }

    /** Ce que Rust demande : ouvrir une adresse, copier, clavier, passer en arrière-plan. */
    private void sorties() {
        String s = Natif.sorties();
        if (s == null || s.isEmpty()) {
            return;
        }
        for (String e : s.split("\u0001")) {
            int i = e.indexOf('\u0002');
            if (i < 0) {
                continue;
            }
            String type = e.substring(0, i), valeur = e.substring(i + 1);
            switch (type) {
                case "ouvrir":
                    try {
                        getContext().startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(valeur)));
                    } catch (Exception ignore) {
                        // Aucune app pour cette adresse : rien à faire.
                    }
                    break;
                case "copier":
                    ClipboardManager cm = (ClipboardManager) getContext().getSystemService(Context.CLIPBOARD_SERVICE);
                    if (cm != null) {
                        cm.setPrimaryClip(ClipData.newPlainText("L Katta", valeur));
                    }
                    break;
                case "clavier":
                    montrerClavier(valeur.equals("1"));
                    break;
                case "fermer":
                    ((Activity) getContext()).moveTaskToBack(true);
                    break;
                default:
                    break;
            }
        }
    }

    private void montrerClavier(boolean oui) {
        InputMethodManager imm = (InputMethodManager) getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm == null) {
            return;
        }
        if (oui) {
            requestFocus();
            imm.restartInput(this);
            imm.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT);
        } else {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
        }
        clavier = oui;
    }

    /** Le clavier s'est montré ou caché (selon les marges de la fenêtre). */
    void clavierVisible(boolean oui) {
        if (clavier && !oui) {
            Natif.clavierFerme();
        }
        clavier = oui;
        invalidate();
    }

    void theme(boolean sombre) {
        if (demarre) {
            Natif.theme(sombre);
            invalidate();
        }
    }

    void sauver() {
        if (demarre) {
            Natif.sauver();
        }
    }

    /** Bouton retour : ferme ce qui est ouvert dans la bulle ; faux s'il n'y avait rien. */
    boolean retour() {
        boolean servi = demarre && Natif.touche(5);
        invalidate();
        return servi;
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        if (!demarre) {
            return false;
        }
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                x0 = e.getX();
                y0 = e.getY();
                yPrec = y0;
                glisse = false;
                return true;
            case MotionEvent.ACTION_MOVE:
                if (!glisse && Math.abs(e.getY() - y0) > seuil) {
                    glisse = true;
                }
                if (glisse) {
                    Natif.glisser(x0, y0, e.getY() - yPrec);
                    yPrec = e.getY();
                    invalidate();
                }
                return true;
            case MotionEvent.ACTION_UP:
                if (!glisse) {
                    Natif.toucher(e.getX(), e.getY());
                    performClick();
                }
                invalidate();
                return true;
            default:
                return true;
        }
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }

    // --- clavier ---------------------------------------------------------------------------

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        info.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES | InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
        info.imeOptions = EditorInfo.IME_ACTION_SEND | EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN;
        return new Connexion(this);
    }

    /**
     * Le clavier écrit dans la saisie de la bulle (en Rust). Le mot en cours de composition
     * (suggestions) est remplacé à chaque changement : effacé, puis réécrit.
     */
    private final class Connexion extends BaseInputConnection {
        private int compose;

        Connexion(View v) {
            super(v, false);
        }

        private int longueur(CharSequence t) {
            return Character.codePointCount(t, 0, t.length());
        }

        @Override
        public boolean setComposingText(CharSequence t, int pos) {
            Natif.effacer(compose);
            Natif.texte(t.toString());
            compose = longueur(t);
            invalidate();
            return true;
        }

        @Override
        public boolean commitText(CharSequence t, int pos) {
            Natif.effacer(compose);
            compose = 0;
            String s = t.toString();
            if (s.equals("\n")) {
                Natif.touche(0);
            } else {
                Natif.texte(s);
            }
            invalidate();
            return true;
        }

        @Override
        public boolean finishComposingText() {
            compose = 0;
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int avant, int apres) {
            int n = Math.max(avant, 0);
            Natif.effacer(n);
            compose = Math.max(0, compose - n);
            invalidate();
            return true;
        }

        @Override
        public boolean performEditorAction(int action) {
            compose = 0;
            Natif.touche(0);
            invalidate();
            return true;
        }

        @Override
        public boolean sendKeyEvent(KeyEvent e) {
            if (e.getAction() == KeyEvent.ACTION_DOWN) {
                touche(e);
            }
            return true;
        }
    }

    @Override
    public boolean onKeyDown(int code, KeyEvent e) {
        if (demarre && touche(e)) {
            return true;
        }
        return super.onKeyDown(code, e);
    }

    /** Une touche (clavier physique, ou envoyée par le clavier à l'écran). */
    private boolean touche(KeyEvent e) {
        switch (e.getKeyCode()) {
            case KeyEvent.KEYCODE_DEL:
                Natif.effacer(1);
                break;
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                Natif.touche(0);
                break;
            case KeyEvent.KEYCODE_DPAD_LEFT:
                Natif.touche(1);
                break;
            case KeyEvent.KEYCODE_DPAD_RIGHT:
                Natif.touche(2);
                break;
            case KeyEvent.KEYCODE_MOVE_HOME:
                Natif.touche(3);
                break;
            case KeyEvent.KEYCODE_MOVE_END:
                Natif.touche(4);
                break;
            case KeyEvent.KEYCODE_ESCAPE:
                Natif.touche(5);
                break;
            default:
                int c = e.getUnicodeChar();
                if (c == 0 || Character.isISOControl(c)) {
                    return false;
                }
                Natif.texte(new String(Character.toChars(c)));
        }
        invalidate();
        return true;
    }
}
