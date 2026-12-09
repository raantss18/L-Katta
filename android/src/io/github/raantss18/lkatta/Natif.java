package io.github.raantss18.lkatta;

import java.nio.ByteBuffer;

/** Fonctions de la partie Rust (apps/lkatta-android/src/jni.rs). Toujours depuis le fil de l'interface. */
final class Natif {
    static {
        System.loadLibrary("lkatta_android");
    }

    private Natif() {}

    static native void demarrer(String dossier, String langue, int largeur, int hauteur, float densite, boolean sombre);

    static native void taille(int largeur, int hauteur, float densite);

    static native void theme(boolean sombre);

    /** Dessine dans le tampon (largeur × hauteur × 4, RGBA prémultiplié) ; délai avant l'image suivante en ms, −1 : aucune. */
    static native int dessiner(ByteBuffer tampon);

    static native void toucher(float x, float y);

    static native void glisser(float x, float y, float dy);

    static native void texte(String t);

    static native void effacer(int n);

    /** 0 Entrée, 1 gauche, 2 droite, 3 début, 4 fin, 5 retour ; rend vrai si la touche a servi. */
    static native boolean touche(int code);

    static native void clavierFerme();

    static native void sauver();

    /** Ce que Java doit faire : enregistrements séparés par \u0001, type et valeur par \u0002. */
    static native String sorties();
}
