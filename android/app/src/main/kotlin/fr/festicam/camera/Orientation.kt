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
 */
object Orientation {
    private fun matrice(a: Float, b: Float, c: Float, d: Float, tx: Float, ty: Float) = floatArrayOf(
        a, c, 0f, 0f,
        b, d, 0f, 0f,
        0f, 0f, 1f, 0f,
        tx, ty, 0f, 1f,
    )

    private val MIROIR = matrice(-1f, 0f, 0f, 1f, 1f, 0f)
    private val RETOURNEMENT = matrice(1f, 0f, 0f, -1f, 0f, 1f)

    private fun composer(vararg matrices: FloatArray) = matrices.reduce { p, q ->
        FloatArray(16) { i -> (0..3).map { k -> p[k * 4 + i % 4] * q[i / 4 * 4 + k] }.sum() }
    }

    /** La sortie montre l'image tournée de [quarts] quarts de tour horaires. */
    private fun tourner(quarts: Int): FloatArray = when (Math.floorMod(quarts, 4)) {
        0 -> matrice(1f, 0f, 0f, 1f, 0f, 0f)
        1 -> matrice(0f, -1f, 1f, 0f, 1f, 0f)
        2 -> matrice(-1f, 0f, 0f, -1f, 1f, 1f)
        else -> matrice(0f, 1f, -1f, 0f, 0f, 1f)
    }

    /**
     * Image envoyée, toujours en largeur et droite quand le téléphone est couché.
     *
     * Tournée d'un quart de tour, l'image est plus haute que large : on en garde le milieu, sur
     * toute la largeur, plutôt que d'ajouter des bandes. Le miroir s'applique en dernier : il
     * inverse toujours la gauche et la droite de ce qu'on voit.
     *
     * @param quartsAffichage quarts de tour horaires qui redressent l'image sur l'écran du téléphone
     */
    fun sortieVersNaturel(
        source: Source,
        quartsAffichage: Int,
        rotation: Int,
        miroir: Boolean,
    ): FloatArray {
        // Une tablette peut garder l'écran en hauteur malgré la consigne de l'application.
        val enHauteur = source.naturelEnHauteur xor (quartsAffichage % 2 != 0)
        val droite = tourner(if (enHauteur) quartsAffichage - 1 else quartsAffichage)
        val etapes = mutableListOf(droite)
        if (source.avant) etapes += MIROIR
        etapes += tourner(rotation / 90)
        if (rotation % 180 != 0) {
            val part = 1f / (source.rapport * source.rapport)
            etapes += matrice(1f, 0f, 0f, part, 0f, (1f - part) / 2f)
        }
        if (miroir) etapes += MIROIR
        return composer(*etapes.toTypedArray())
    }

    /** Inverse haut et bas de la sortie. */
    fun retourner(m: FloatArray): FloatArray = composer(m, RETOURNEMENT)
}
