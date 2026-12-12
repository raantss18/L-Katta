package io.github.raantss18.lkatta;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.DocumentsContract;
import android.provider.Settings;

/**
 * Dossier d'un projet de cette tablette pour la section Code (bloc A5). D'abord « l'accès à
 * tous les fichiers » s'il manque (page d'Android ; avant Android 11, la permission de
 * stockage), puis le sélecteur de dossier d'Android. Le chemin choisi est rendu à Rust par
 * {@code Natif.dossier} : vide si rien n'est choisi, « ! » sans accès, « ? » si le dossier
 * n'est pas sur la tablette (dossier en ligne). Le maki se limite ensuite lui-même à ce
 * dossier (apps/lkatta-android/src/fichiers.rs). Activité transparente, le temps du choix.
 */
public final class Dossier extends Activity {
    static final String ROUVRIR = "rouvrir";
    private static final int ACCES = 1, CHOIX = 2, PERMISSION = 3;

    @Override
    protected void onCreate(Bundle etat) {
        super.onCreate(etat);
        if (etat != null) {
            return;
        }
        Hote.Outils.initialiser(this);
        if (Hote.Outils.fichiers(this)) {
            choisir();
        } else {
            demander();
        }
    }

    private void demander() {
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                startActivityForResult(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:" + getPackageName())), ACCES);
            } catch (Exception e) {
                try {
                    startActivityForResult(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION), ACCES);
                } catch (Exception f) {
                    finir("!");
                }
            }
        } else {
            requestPermissions(new String[] {Manifest.permission.READ_EXTERNAL_STORAGE, Manifest.permission.WRITE_EXTERNAL_STORAGE}, PERMISSION);
        }
    }

    private void apresAcces() {
        boolean oui = Hote.Outils.fichiers(this);
        Natif.fichiers(oui);
        if (oui) {
            choisir();
        } else {
            finir("!");
        }
    }

    @Override
    public void onRequestPermissionsResult(int code, String[] permissions, int[] resultats) {
        apresAcces();
    }

    private void choisir() {
        try {
            startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE), CHOIX);
        } catch (Exception e) {
            finir("");
        }
    }

    @Override
    protected void onActivityResult(int code, int resultat, Intent data) {
        if (code == ACCES) {
            apresAcces();
            return;
        }
        Uri u = resultat == RESULT_OK && data != null ? data.getData() : null;
        finir(u == null ? "" : chemin(u));
    }

    /** Chemin du dossier choisi, s'il est sur la tablette (stockage interne ou carte SD). */
    static String chemin(Uri u) {
        if (!"com.android.externalstorage.documents".equals(u.getAuthority())) {
            return "?";
        }
        String id;
        try {
            id = DocumentsContract.getTreeDocumentId(u);
        } catch (Exception e) {
            return "?";
        }
        int i = id.indexOf(':');
        String volume = i < 0 ? id : id.substring(0, i), rel = i < 0 ? "" : id.substring(i + 1);
        String base = "primary".equalsIgnoreCase(volume) ? Environment.getExternalStorageDirectory().getAbsolutePath() : "/storage/" + volume;
        return rel.isEmpty() ? base : base + "/" + rel;
    }

    private void finir(String chemin) {
        Natif.dossier(chemin);
        BulleVue.reveiller();
        if (getIntent().getBooleanExtra(ROUVRIR, false)) {
            Hote.Outils.lancerFlottant(this, true);
        }
        finish();
    }
}
