package fr.festicam.camera

import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Dossier personnel des photos, et file d'attente tant que l'ordinateur n'est pas relié. */
class Photos(private val contexte: Context) {
    private val memoire = contexte.getSharedPreferences("photos", Context.MODE_PRIVATE)

    fun dossierAffiche(): String = memoire.getString(AFFICHE, DEFAUT_AFFICHE) ?: DEFAUT_AFFICHE

    fun dossier(): File {
        val chemin = memoire.getString(CHEMIN, null)
        if (!chemin.isNullOrBlank()) return File(chemin)
        return File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES), "FestiCam")
    }

    fun choisir(uri: Uri?) {
        if (uri == null) return
        val chemin = cheminDepuisArbre(uri) ?: return
        val fichier = File(chemin)
        fichier.mkdirs()
        memoire.edit()
            .putString(CHEMIN, fichier.absolutePath)
            .putString(AFFICHE, cheminAffiche(fichier))
            .apply()
        ecrireCheminPourOrdinateur()
    }

    fun enregistrer(jpeg: ByteArray, relie: Boolean): Boolean {
        val dossier = dossier()
        if (!dossier.exists() && !dossier.mkdirs()) {
            val repli = contexte.getExternalFilesDir("photos") ?: return false
            if (!repli.exists() && !repli.mkdirs()) return false
            return ecrire(repli, jpeg, relie)
        }
        return ecrire(dossier, jpeg, relie)
    }

    fun enAttente(): Int = dossier().listFiles { f -> f.isFile && f.name.endsWith(".jpg") }?.size ?: 0

    fun ecrireCheminPourOrdinateur() {
        val dossier = dossier()
        val relatif = relatifSdcard(dossier) ?: return
        val cible = File("/sdcard/FestiCam")
        cible.mkdirs()
        File(cible, "dossier-photos.txt").writeText(relatif)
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

    private fun cheminDepuisArbre(uri: Uri): String? {
        if (Build.VERSION.SDK_INT < 21) return null
        val id = DocumentsContract.getTreeDocumentId(uri) ?: return null
        val morceaux = id.split(":", limit = 2)
        if (morceaux.size != 2) return null
        val racine = if (morceaux[0] == "primary") "/sdcard" else "/storage/${morceaux[0]}"
        return if (morceaux[1].isEmpty()) racine else "$racine/${morceaux[1]}"
    }

    private fun cheminAffiche(dossier: File): String {
        val relatif = relatifSdcard(dossier) ?: return dossier.absolutePath
        return relatif.replace("Pictures", "Images")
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
        const val CHEMIN = "chemin"
        const val AFFICHE = "affiche"
        const val ATTENTE = "attente"
        const val DEFAUT_AFFICHE = "Images/FestiCam"
    }
}
