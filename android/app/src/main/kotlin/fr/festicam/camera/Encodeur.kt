package fr.festicam.camera

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.view.Surface
import java.io.IOException
import java.nio.ByteBuffer
import kotlin.concurrent.thread

/** Encodeur H.264 du téléphone, alimenté par une surface. */
class Encodeur private constructor(
    val largeur: Int,
    val hauteur: Int,
    private val codec: MediaCodec,
    val surface: Surface,
    private val sortie: Sortie,
) {
    /** Appelée depuis le fil de lecture de l'encodeur. */
    interface Sortie {
        fun configuration(encodeur: Encodeur, donnees: ByteArray)
        fun image(encodeur: Encodeur, horodatageUs: Long, cle: Boolean, donnees: ByteBuffer)
        fun panne(encodeur: Encodeur)
    }

    @Volatile
    private var actif = true

    private val lecture = thread(name = "encodeur", start = false) { lire() }

    fun demanderImageCle() {
        if (!actif) return
        try {
            codec.setParameters(Bundle().apply { putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0) })
        } catch (_: IllegalStateException) {
        }
    }

    fun arreter() {
        actif = false
        lecture.join(1000)
        try {
            codec.stop()
        } catch (_: IllegalStateException) {
        }
        codec.release()
        surface.release()
    }

    private fun lire() {
        val infos = MediaCodec.BufferInfo()
        var configurationEnvoyee = false
        try {
            while (actif) {
                val indice = codec.dequeueOutputBuffer(infos, ATTENTE_US)
                if (indice == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED && !configurationEnvoyee) {
                    // Certains encodeurs ne donnent SPS et PPS qu'ici, d'autres que dans un tampon.
                    lireConfiguration(codec.outputFormat)?.let {
                        sortie.configuration(this, it)
                        configurationEnvoyee = true
                    }
                }
                if (indice < 0) continue
                val tampon = codec.getOutputBuffer(indice)
                if (tampon != null && infos.size > 0 && actif) {
                    tampon.position(infos.offset)
                    tampon.limit(infos.offset + infos.size)
                    if (infos.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                        val donnees = ByteArray(infos.size)
                        tampon.get(donnees)
                        sortie.configuration(this, donnees)
                        configurationEnvoyee = true
                    } else {
                        val cle = infos.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME != 0
                        sortie.image(this, infos.presentationTimeUs, cle, tampon)
                    }
                }
                codec.releaseOutputBuffer(indice, false)
            }
        } catch (e: IllegalStateException) {
            if (actif) {
                Log.w(TAG, "l'encodeur s'est arrêté", e)
                actif = false
                sortie.panne(this)
            }
        }
    }

    private fun lireConfiguration(format: MediaFormat): ByteArray? {
        val sps = format.getByteBuffer("csd-0") ?: return null
        val pps = format.getByteBuffer("csd-1")
        val donnees = ByteArray(sps.remaining() + (pps?.remaining() ?: 0))
        val taille = sps.remaining()
        sps.duplicate().get(donnees, 0, taille)
        pps?.duplicate()?.get(donnees, taille, donnees.size - taille)
        return donnees
    }

    companion object {
        private const val TAG = "FestiCam"
        private const val TYPE = "video/avc"
        private const val ATTENTE_US = 20_000L
        private const val IMAGES_PAR_SECONDE = 30

        /** Encodeurs H.264 du téléphone, les matériels d'abord. */
        fun disponibles(): List<String> = infos().map { it.name }.distinct()

        /** Vrai si le meilleur encodeur du téléphone accepte cette taille. */
        fun accepte(largeur: Int, hauteur: Int): Boolean =
            infos().firstOrNull()?.getCapabilitiesForType(TYPE)?.videoCapabilities
                ?.isSizeSupported(largeur, hauteur) ?: false

        private fun infos(): List<MediaCodecInfo> =
            MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { info ->
                info.isEncoder && info.supportedTypes.any { it.equals(TYPE, ignoreCase = true) }
            }.sortedBy { if (logiciel(it)) 1 else 0 }

        private fun logiciel(info: MediaCodecInfo): Boolean =
            if (Build.VERSION.SDK_INT >= 29) {
                info.isSoftwareOnly
            } else {
                info.name.startsWith("OMX.google.") || info.name.startsWith("c2.android.")
            }

        /** Démarre l'encodeur [nom] à cette taille, ou renvoie `null` s'il la refuse. */
        fun ouvrir(nom: String, largeur: Int, hauteur: Int, sortie: Sortie): Encodeur? {
            val codec = try {
                MediaCodec.createByCodecName(nom)
            } catch (e: IOException) {
                Log.w(TAG, "$nom indisponible", e)
                return null
            } catch (e: IllegalArgumentException) {
                Log.w(TAG, "$nom indisponible", e)
                return null
            }
            var surface: Surface? = null
            try {
                val capacites = codec.codecInfo.getCapabilitiesForType(TYPE).videoCapabilities
                if (capacites == null || !capacites.isSizeSupported(largeur, hauteur)) {
                    Log.i(TAG, "$nom refuse $largeur x $hauteur")
                    codec.release()
                    return null
                }
                val debit = capacites.bitrateRange.clamp(largeur * hauteur * 6)
                val format = MediaFormat.createVideoFormat(TYPE, largeur, hauteur).apply {
                    setInteger(
                        MediaFormat.KEY_COLOR_FORMAT,
                        MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface,
                    )
                    setInteger(MediaFormat.KEY_BIT_RATE, debit)
                    setInteger(MediaFormat.KEY_FRAME_RATE, IMAGES_PAR_SECONDE)
                    setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
                    if (Build.VERSION.SDK_INT >= 23) setInteger(MediaFormat.KEY_PRIORITY, 0)
                }
                codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                surface = codec.createInputSurface()
                codec.start()
            } catch (e: RuntimeException) {
                // MediaCodec.CodecException, IllegalStateException, IllegalArgumentException :
                // les anciens encodeurs échouent de façons variées, on passe au suivant.
                Log.w(TAG, "$nom échoue en $largeur x $hauteur", e)
                surface?.release()
                codec.release()
                return null
            }
            Log.i(TAG, "encodeur $nom en $largeur x $hauteur")
            return Encodeur(largeur, hauteur, codec, surface, sortie).also { it.lecture.start() }
        }
    }
}
