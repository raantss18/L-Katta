package io.github.raantss18.lkatta;

import android.content.Context;
import android.os.Build;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.security.KeyStore;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Identité de liaison de cet appareil (docs/ANDROID.md, étape 6c) : clé privée X25519 et clé du
 * coffre (64 octets), chiffrées en AES-GCM par une clé de l'Android Keystore qui n'en sort
 * jamais. Le fichier chiffré est dans noBackupFilesDir (jamais sauvegardé ni copié ailleurs).
 * La partie Rust crée l'identité ; Java ne fait que la ranger et la rendre.
 */
final class Identite {
    private static final String ALIAS = "lkatta-liaison";
    private static final byte[] ENTETE = {'L', 'K', 'K', '1'};
    private static final int IV = 12;

    private Identite() {}

    private static File fichier(Context c) {
        return new File(c.getNoBackupFilesDir(), "identite-liaison.ks");
    }

    private static SecretKey cle() throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (!ks.containsAlias(ALIAS)) {
            KeyGenerator g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
            g.init(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build());
            return g.generateKey();
        }
        return (SecretKey) ks.getKey(ALIAS, null);
    }

    /** Au démarrage : l'identité déchiffrée (s'il y en a une), le nom et le genre de l'appareil. */
    static void charger(Context c) {
        byte[] brute = null;
        try {
            brute = lire(c);
        } catch (Exception e) {
            // Illisible (Keystore effacé, fichier abîmé) : une identité neuve sera créée à la
            // prochaine liaison, et les ordinateurs liés seront à relier.
            brute = null;
        }
        boolean telephone = c.getResources().getConfiguration().smallestScreenWidthDp < 600;
        String nom = Build.MODEL == null ? "Android" : Build.MODEL;
        Natif.identite(brute, nom, telephone);
        if (brute != null) {
            Arrays.fill(brute, (byte) 0);
        }
    }

    /** Une identité neuve attend : la chiffrer et l'écrire, puis l'effacer de la mémoire. */
    static void garder(Context c) {
        byte[] b = Natif.identiteAGarder();
        if (b == null) {
            return;
        }
        try {
            ecrire(c, b);
        } catch (Exception e) {
            android.util.Log.e("lkatta", "identité de liaison non gardée", e);
        } finally {
            Arrays.fill(b, (byte) 0);
        }
    }

    private static byte[] lire(Context c) throws Exception {
        File f = fichier(c);
        if (!f.exists()) {
            return null;
        }
        byte[] tout = Files.readAllBytes(f.toPath());
        if (tout.length <= ENTETE.length + IV || !Arrays.equals(Arrays.copyOf(tout, ENTETE.length), ENTETE)) {
            throw new IOException("identité illisible");
        }
        Cipher ch = Cipher.getInstance("AES/GCM/NoPadding");
        ch.init(Cipher.DECRYPT_MODE, cle(), new GCMParameterSpec(128, tout, ENTETE.length, IV));
        return ch.doFinal(tout, ENTETE.length + IV, tout.length - ENTETE.length - IV);
    }

    private static void ecrire(Context c, byte[] b) throws Exception {
        Cipher ch = Cipher.getInstance("AES/GCM/NoPadding");
        ch.init(Cipher.ENCRYPT_MODE, cle());
        byte[] iv = ch.getIV();
        byte[] chiffre = ch.doFinal(b);
        File f = fichier(c);
        File tmp = new File(f.getParentFile(), f.getName() + ".tmp");
        try (FileOutputStream o = new FileOutputStream(tmp)) {
            o.write(ENTETE);
            o.write(iv);
            o.write(chiffre);
            o.getFD().sync();
        }
        if (!tmp.renameTo(f)) {
            tmp.delete();
            throw new IOException("identité non écrite");
        }
    }
}
