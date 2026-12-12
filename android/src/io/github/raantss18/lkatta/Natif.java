package io.github.raantss18.lkatta;

import java.nio.ByteBuffer;

/** Fonctions de la partie Rust (apps/lkatta-android/src/jni.rs). Toujours depuis le fil de l'interface. */
final class Natif {
    static {
        System.loadLibrary("lkatta_android");
    }

    private Natif() {}

    /** Premier appel (sans effet ensuite, sauf le thème) : dossier privé, langue d'Android, densité, thème sombre. */
    static native void initialiser(String dossier, String langue, float densite, boolean sombre);

    static native void taille(int largeur, int hauteur, float densite);

    static native void theme(boolean sombre);

    /** Identité de liaison déchiffrée par le Keystore (64 octets, ou null), nom et genre de l'appareil. */
    static native void identite(byte[] brute, String nom, boolean telephone);

    /** Identité neuve à chiffrer par le Keystore et à garder (null s'il n'y en a pas). */
    static native byte[] identiteAGarder();

    /** Langue de L Katta (« fr », « en ») : celle des réglages, sinon celle d'Android. */
    static native String langue();

    /** Réglage « maki flottant » allumé ? */
    static native boolean flottant();

    /** Android autorise-t-il la superposition ? (les réglages le disent) */
    static native void superposition(boolean oui);

    /** Plein écran, ou bulle flottante : feuille du bas (téléphone) ou à côté du maki du bord. */
    static native void disposer(boolean flottante, boolean telephone, boolean droite, float y, float largeur);

    /** La bulle flottante s'ouvre ou se ferme. */
    static native void montrer(boolean oui);

    /** Un appui ailleurs peut-il fermer la bulle flottante ? */
    static native boolean fermable();

    /** Fichiers joints copiés (chemins séparés par \u0001 ; « !nom » : trop gros). */
    static native void pieces(String liste);

    static native String dossierPieces();

    /** Texte du code d'appairage trouvé dans une image en niveaux de gris, ou null (Scan). */
    static native String qr(byte[] gris, int largeur, int hauteur, int pas);

    /** Android n'a pas installé la mise à jour : son message. */
    static native void majRefusee(String message);

    /** Code QR lu : rejoindre l'ordinateur qui l'affiche. */
    static native void qrLu(String texte);

    /**
     * Notifications relevées sur les ordinateurs liés (« titre\u0002texte » séparées par
     * \u0001). Bloquant : seulement depuis le fil de `Releve`, jamais celui de l'interface.
     */
    static native String releve();

    /** Une notification d'Android (service {@code Ecoute}, bloc A4). */
    static native void notification(String paquet, String app, String titre, String texte, String categorie);

    /** Android donne-t-il l'accès aux notifications ? */
    static native void ecoute(boolean oui);

    /** Android donne-t-il « l'accès à tous les fichiers » ? (bloc A5) */
    static native void fichiers(boolean oui);

    /** Dossier de projet choisi sur la tablette (vide : rien ; « ! » : pas d'accès ; « ? » : pas sur la tablette). */
    static native void dossier(String chemin);

    /** Attend au plus {@code ms} qu'un ordinateur lié fasse signe ; vrai s'il faut relever. */
    static native boolean veille(long ms);

    /** Fichier reçu de l'appareil `de` rangé sous `nom` dans `lieu` (vide : pas rangé). */
    static native void range(String de, String nom, String lieu);

    /** Texte copié, lu à la demande de Rust (sortie « presse ») ; vide s'il n'y en a pas. */
    static native void presse(String texte);

    /** Dessine dans le tampon (largeur × hauteur × 4, RGBA prémultiplié) ; délai avant l'image suivante en ms, −1 : aucune. */
    static native int dessiner(ByteBuffer tampon);

    /** Le maki du bord, dans sa petite fenêtre. */
    static native int dessinerBord(ByteBuffer tampon, int largeur, int hauteur, boolean droite);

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
