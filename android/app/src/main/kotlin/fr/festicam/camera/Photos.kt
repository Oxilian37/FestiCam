package fr.festicam.camera

import android.content.Context
import android.os.Environment
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Photos du mode Photo : toujours le dossier FestiCam, et file d'attente hors connexion. */
class Photos(private val contexte: Context) {
    private val memoire = contexte.getSharedPreferences("photos", Context.MODE_PRIVATE)

    fun dossier(): File {
        val voulu = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES), "FestiCam")
        if (preparer(voulu)) return voulu
        val repli = contexte.getExternalFilesDir("photos") ?: File(contexte.filesDir, "photos")
        preparer(repli)
        return repli
    }

    fun preparer() {
        dossier()
        ecrireCheminPourOrdinateur()
    }

    fun enregistrer(jpeg: ByteArray, relie: Boolean): Boolean {
        val dossier = dossier()
        if (!preparer(dossier)) return false
        return ecrire(dossier, jpeg, relie)
    }

    fun enAttente(): Int = try {
        dossier().listFiles { f -> f.isFile && f.name.endsWith(".jpg") }?.size ?: 0
    } catch (_: Exception) {
        0
    }

    fun ecrireCheminPourOrdinateur() {
        val relatif = relatifSdcard(dossier()) ?: return
        ecrireTexte(File("/sdcard/FestiCam/dossier-photos.txt"), relatif)
        contexte.getExternalFilesDir(null)?.let { ecrireTexte(File(it, "dossier-photos.txt"), relatif) }
    }

    private fun preparer(dossier: File): Boolean = try {
        dossier.exists() || dossier.mkdirs()
    } catch (_: Exception) {
        false
    }

    private fun ecrire(dossier: File, jpeg: ByteArray, relie: Boolean): Boolean {
        val nom = "IMG_" + SimpleDateFormat("yyyyMMdd_HHmmss_SSS", Locale.US).format(Date()) + ".jpg"
        return try {
            File(dossier, nom).writeBytes(jpeg)
            ecrireCheminPourOrdinateur()
            if (!relie) {
                memoire.edit().putInt(ATTENTE, enAttente()).apply()
            }
            true
        } catch (_: Exception) {
            false
        }
    }

    private fun ecrireTexte(fichier: File, texte: String) {
        try {
            fichier.parentFile?.mkdirs()
            fichier.writeText(texte)
        } catch (_: Exception) {
        }
    }

    private fun relatifSdcard(dossier: File): String? {
        val chemin = dossier.absolutePath
        return when {
            chemin.startsWith("/sdcard/") -> chemin.removePrefix("/sdcard/")
            chemin.startsWith("/storage/emulated/0/") -> chemin.removePrefix("/storage/emulated/0/")
            else -> null
        }
    }

    private companion object {
        const val ATTENTE = "attente"
    }
}
