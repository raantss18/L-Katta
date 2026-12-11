package io.github.raantss18.lkatta;

import android.content.ContentResolver;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;
import android.webkit.MimeTypeMap;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Range un fichier reçu d'un ordinateur lié dans Téléchargements › L Katta, par le MediaStore
 * d'Android (aucune permission : l'app ne voit que ce qu'elle y a mis). Le fichier est déjà
 * vérifié par Rust (taille, condensé). Il n'est jamais ouvert ni lancé.
 * Avant Android 10 (pas de MediaStore.Downloads sans permission) : dossier Téléchargements
 * propre à l'app (Android/data/…/files/Download/L Katta).
 */
final class Rangement {
    private static final String SOUS_DOSSIER = "L Katta";

    private Rangement() {}

    /** Rend { nom final, lieu } ; lieu vide si le fichier n'a pas pu être rangé. */
    static String[] ranger(Context c, File f) {
        String nom = f.getName();
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                return media(c, f, nom);
            }
            File d = new File(c.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), SOUS_DOSSIER);
            d.mkdirs();
            File cible = new File(d, nom);
            for (int n = 2; cible.exists(); n++) {
                cible = new File(d, numeroter(nom, n));
            }
            try (InputStream in = new FileInputStream(f); OutputStream out = new FileOutputStream(cible)) {
                copier(in, out);
            }
            return new String[] {cible.getName(), d.getAbsolutePath()};
        } catch (Exception e) {
            return new String[] {nom, ""};
        }
    }

    private static String[] media(Context c, File f, String nom) throws Exception {
        ContentResolver cr = c.getContentResolver();
        ContentValues v = new ContentValues();
        v.put(MediaStore.MediaColumns.DISPLAY_NAME, nom);
        v.put(MediaStore.MediaColumns.MIME_TYPE, type(nom));
        v.put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/" + SOUS_DOSSIER);
        v.put(MediaStore.MediaColumns.IS_PENDING, 1);
        Uri u = cr.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v);
        if (u == null) {
            return new String[] {nom, ""};
        }
        try (InputStream in = new FileInputStream(f); OutputStream out = cr.openOutputStream(u)) {
            if (out == null) {
                throw new java.io.IOException("pas de flux");
            }
            copier(in, out);
        } catch (Exception e) {
            cr.delete(u, null, null);
            return new String[] {nom, ""};
        }
        v.clear();
        v.put(MediaStore.MediaColumns.IS_PENDING, 0);
        cr.update(u, v, null, null);
        // Android renomme si le nom est pris (« rapport (1).pdf ») : le nom final est relu.
        String fin = nom;
        try (Cursor k = cr.query(u, new String[] {MediaStore.MediaColumns.DISPLAY_NAME}, null, null, null)) {
            if (k != null && k.moveToFirst() && !k.isNull(0)) {
                fin = k.getString(0);
            }
        }
        return new String[] {fin, Hote.Outils.t("Téléchargements › L Katta", "Downloads › L Katta")};
    }

    /** Type d'après l'extension ; inconnu : binaire. */
    private static String type(String nom) {
        int i = nom.lastIndexOf('.');
        String t = i > 0 ? MimeTypeMap.getSingleton().getMimeTypeFromExtension(nom.substring(i + 1).toLowerCase(java.util.Locale.ROOT)) : null;
        return t != null ? t : "application/octet-stream";
    }

    private static String numeroter(String nom, int n) {
        int i = nom.lastIndexOf('.');
        return i > 0 ? nom.substring(0, i) + " (" + n + ")" + nom.substring(i) : nom + " (" + n + ")";
    }

    private static void copier(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] b = new byte[262144];
        int r;
        while ((r = in.read(b)) > 0) {
            out.write(b, 0, r);
        }
    }
}
