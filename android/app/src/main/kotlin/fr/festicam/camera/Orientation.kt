package fr.festicam.camera

/**
 * Forme de l'image de la caméra.
 *
 * @param rapport largeur sur hauteur du capteur, toujours en largeur
 * @param hauteur petit côté de l'image, en pixels
 * @param orientationCapteur angle du capteur par rapport à la position naturelle du téléphone
 */
class Source(
    val rapport: Float,
    val hauteur: Int,
    private val orientationCapteur: Int,
    val avant: Boolean,
) {
    /** Vrai si l'image droite, téléphone en position naturelle, est plus haute que large. */
    val naturelEnHauteur: Boolean get() = orientationCapteur % 180 != 0
}

/**
 * Android fournit l'image droite pour la position naturelle du téléphone, en miroir pour la caméra
 * avant. Les matrices ci-dessous vont des coordonnées de la sortie (0 à 1, origine en bas à gauche)
 * à celles de cette image « naturelle ».
 *
 * L'image envoyée reste toujours en largeur, car d'anciens encodeurs refusent les tailles en
 * hauteur. L'ordinateur la redresse avec le nombre de quarts de tour joint à chaque image.
 */
object Orientation {
    private fun matrice(a: Float, b: Float, c: Float, d: Float, tx: Float, ty: Float) = floatArrayOf(
        a, c, 0f, 0f,
        b, d, 0f, 0f,
        0f, 0f, 1f, 0f,
        tx, ty, 0f, 1f,
    )

    /** La sortie montre l'image naturelle tournée de [quarts] quarts de tour horaires. */
    fun sortieVersNaturel(quarts: Int): FloatArray = when (Math.floorMod(quarts, 4)) {
        0 -> matrice(1f, 0f, 0f, 1f, 0f, 0f)
        1 -> matrice(0f, -1f, 1f, 0f, 1f, 0f)
        2 -> matrice(-1f, 0f, 0f, -1f, 1f, 1f)
        else -> matrice(0f, 1f, -1f, 0f, 0f, 1f)
    }

    /** Image envoyée : en largeur, et sans effet miroir pour que les textes restent lisibles. */
    fun envoiVersNaturel(source: Source): FloatArray {
        val m = sortieVersNaturel(if (source.naturelEnHauteur) 3 else 0)
        if (source.avant) {
            m[0] = -m[0]
            m[4] = -m[4]
            m[12] = 1f - m[12]
        }
        return m
    }

    /** Inverse haut et bas de la sortie. */
    fun retourner(m: FloatArray): FloatArray {
        val r = m.copyOf()
        r[4] = -m[4]
        r[5] = -m[5]
        r[12] = m[12] + m[4]
        r[13] = m[13] + m[5]
        return r
    }

    /**
     * Quarts de tour horaires qui redressent l'image envoyée.
     *
     * @param inclinaison rotation horaire du téléphone depuis sa position naturelle, en degrés
     */
    fun quartsPourRedresser(source: Source, inclinaison: Int): Int {
        val base = if (source.naturelEnHauteur) 1 else 0
        val quarts = Math.floorMod(inclinaison, 360) / 90
        return Math.floorMod(base + if (source.avant) -quarts else quarts, 4)
    }
}
