package fr.festicam.camera

import java.nio.ByteBuffer

/** Voir telephones/PROTOCOLE.md. */
object Protocole {
    const val ADRESSE = "festicam-camera"
    const val VERSION = 1
    const val TAILLE_ENTETE = 5
    const val TAILLE_MAX = 8 * 1024 * 1024
    val MARQUE = "FESTICAM".toByteArray(Charsets.US_ASCII)

    const val PRESENTATION = 1
    const val ETAT = 2
    const val FORMAT = 3
    const val IMAGE = 4
    const val PONG = 5
    const val REFUS = 6

    const val REGLER = 17
    const val DEMARRER = 18
    const val ARRETER = 19
    const val IMAGE_CLE = 20
    const val PING = 21

    const val CODEC_H264 = 1
    const val CODEC_JPEG = 2

    fun ouverture(): ByteArray =
        ByteBuffer.allocate(10).put(MARQUE).putShort(VERSION.toShort()).array()

    fun message(genre: Int, contenu: ByteArray): ByteArray =
        ByteBuffer.allocate(TAILLE_ENTETE + contenu.size)
            .put(genre.toByte()).putInt(contenu.size).put(contenu).array()

    fun message(genre: Int, json: String): ByteArray = message(genre, json.toByteArray(Charsets.UTF_8))

    fun format(codec: Int, largeur: Int, hauteur: Int, configuration: ByteArray): ByteArray =
        message(
            FORMAT,
            ByteBuffer.allocate(5 + configuration.size)
                .put(codec.toByte()).putShort(largeur.toShort()).putShort(hauteur.toShort())
                .put(configuration).array(),
        )

    fun image(horodatageUs: Long, cle: Boolean, quartsDeTour: Int, donnees: ByteBuffer): ByteArray =
        ByteBuffer.allocate(TAILLE_ENTETE + 10 + donnees.remaining())
            .put(IMAGE.toByte()).putInt(10 + donnees.remaining())
            .putLong(horodatageUs).put(if (cle) 1 else 0).put(quartsDeTour.toByte())
            .put(donnees).array()
}
