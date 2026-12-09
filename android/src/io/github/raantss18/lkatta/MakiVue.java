package io.github.raantss18.lkatta;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Rect;
import android.os.Build;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

import java.nio.ByteBuffer;
import java.util.Collections;

/**
 * Le maki du bord : sa petite fenêtre flottante. Il se dessine seulement quand quelque chose
 * change (Rust rend −1 sinon). Un appui ouvre ou ferme la bulle ; on le fait glisser pour le
 * changer de place, il rejoint alors le bord le plus proche.
 */
final class MakiVue extends View {
    private final Flottant service;
    private final int seuil;
    private Bitmap image;
    private ByteBuffer tampon;
    private float xPrec, yPrec, x0, y0;
    private boolean glisse;

    MakiVue(Flottant service) {
        super(service);
        this.service = service;
        seuil = ViewConfiguration.get(service).getScaledTouchSlop();
    }

    @Override
    protected void onSizeChanged(int w, int h, int ow, int oh) {
        if (w > 0 && h > 0) {
            image = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
            tampon = ByteBuffer.allocateDirect(w * h * 4);
            // Au bord de l'écran, Android prendrait le glisser pour son geste « retour » :
            // la place du maki lui est soustraite.
            if (Build.VERSION.SDK_INT >= 29) {
                setSystemGestureExclusionRects(Collections.singletonList(new Rect(0, 0, w, h)));
            }
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (image == null) {
            return;
        }
        tampon.rewind();
        int delai = Natif.dessinerBord(tampon, image.getWidth(), image.getHeight(), service.droite());
        tampon.rewind();
        image.copyPixelsFromBuffer(tampon);
        canvas.drawBitmap(image, 0, 0, null);
        if (delai >= 0) {
            postInvalidateDelayed(Math.max(16, delai));
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        switch (e.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                x0 = xPrec = e.getRawX();
                y0 = yPrec = e.getRawY();
                glisse = false;
                return true;
            case MotionEvent.ACTION_MOVE:
                if (!glisse && Math.hypot(e.getRawX() - x0, e.getRawY() - y0) > seuil) {
                    glisse = true;
                }
                if (glisse) {
                    service.deplacerMaki(Math.round(e.getRawX() - xPrec), Math.round(e.getRawY() - yPrec));
                    xPrec = e.getRawX();
                    yPrec = e.getRawY();
                }
                return true;
            case MotionEvent.ACTION_UP:
                if (glisse) {
                    service.poserMaki();
                } else {
                    performClick();
                    service.basculer();
                }
                return true;
            default:
                return true;
        }
    }

    @Override
    public boolean performClick() {
        return super.performClick();
    }
}
