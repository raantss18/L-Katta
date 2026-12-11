package io.github.raantss18.lkatta;

import android.app.Activity;
import android.content.ClipData;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * Trombone : le sélecteur de fichiers d'Android (rien à autoriser : la personne choisit chaque
 * fichier). Les fichiers choisis sont copiés dans le dossier privé de l'app et passés à Rust :
 * joints au prochain message (16 Mo au plus chacun, Rust en lit le début) ou envoyés à un
 * ordinateur lié (2 Go au plus, s'il reste la place de la copie). Activité transparente,
 * le temps du choix ; elle rouvre ensuite la bulle flottante si elle venait de là.
 */
public final class Choix extends Activity {
    static final String ROUVRIR = "rouvrir";
    /** Choisis pour un ordinateur lié : gros fichiers permis (la copie part ensuite, puis est effacée). */
    static final String ENVOI = "envoi";
    private static final long MAX_JOINT = 16L * 1024 * 1024;
    private static final long MAX_ENVOI = 2L * 1024 * 1024 * 1024;
    /** Place gardée libre en plus de la copie. */
    private static final long MARGE = 64L * 1024 * 1024;

    @Override
    protected void onCreate(Bundle etat) {
        super.onCreate(etat);
        if (etat != null) {
            return;
        }
        Hote.Outils.initialiser(this);
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        try {
            startActivityForResult(i, 1);
        } catch (Exception e) {
            finir("");
        }
    }

    @Override
    protected void onActivityResult(int code, int resultat, Intent data) {
        List<Uri> uris = new ArrayList<Uri>();
        if (resultat == RESULT_OK && data != null) {
            ClipData clip = data.getClipData();
            if (clip != null) {
                for (int n = 0; n < clip.getItemCount() && n < 8; n++) {
                    uris.add(clip.getItemAt(n).getUri());
                }
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        StringBuilder liste = new StringBuilder();
        File dossier = new File(Natif.dossierPieces());
        for (Uri u : uris) {
            String e = copier(u, dossier);
            if (e != null) {
                if (liste.length() > 0) {
                    liste.append('\u0001');
                }
                liste.append(e);
            }
        }
        finir(liste.toString());
    }

    private void finir(String liste) {
        Natif.pieces(liste);
        if (getIntent().getBooleanExtra(ROUVRIR, false)) {
            Hote.Outils.lancerFlottant(this, true);
        }
        finish();
    }

    /** Copie le fichier ; rend son chemin, « !nom » s'il est trop gros, null en cas d'échec. */
    private String copier(Uri u, File dossier) {
        String nom = "fichier";
        long taille = -1;
        try (Cursor c = getContentResolver().query(u, new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE}, null, null, null)) {
            if (c != null && c.moveToFirst()) {
                if (!c.isNull(0)) {
                    nom = c.getString(0);
                }
                if (!c.isNull(1)) {
                    taille = c.getLong(1);
                }
            }
        } catch (Exception e) {
            // Nom inconnu : « fichier ».
        }
        nom = nom.replaceAll("[/\\\\\\u0000-\\u001f]", "_");
        long max = getIntent().getBooleanExtra(ENVOI, false) ? MAX_ENVOI : MAX_JOINT;
        if (taille > max) {
            return "!" + nom;
        }
        dossier.mkdirs();
        if (taille > 0 && dossier.getUsableSpace() < taille + MARGE) {
            return "!" + nom;
        }
        File f = new File(dossier, nom);
        for (int n = 2; f.exists(); n++) {
            f = new File(dossier, n + "-" + nom);
        }
        try (InputStream in = getContentResolver().openInputStream(u); OutputStream out = new FileOutputStream(f)) {
            if (in == null) {
                return null;
            }
            byte[] b = new byte[65536];
            long total = 0;
            int r;
            while ((r = in.read(b)) > 0) {
                total += r;
                if (total > max) {
                    out.close();
                    f.delete();
                    return "!" + nom;
                }
                out.write(b, 0, r);
            }
            return f.getAbsolutePath();
        } catch (Exception e) {
            f.delete();
            return null;
        }
    }
}
