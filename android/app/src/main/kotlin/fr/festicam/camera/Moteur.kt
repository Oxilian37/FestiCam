package fr.festicam.camera

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.util.Range
import android.util.Size
import android.view.Surface
import java.nio.ByteBuffer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.abs

enum class Objectif(val code: String, val nom: Int, val facing: Int) {
    ARRIERE("arriere", R.string.camera_arriere, CameraMetadata.LENS_FACING_BACK),
    AVANT("avant", R.string.camera_avant, CameraMetadata.LENS_FACING_FRONT),
}

enum class Qualite(val hauteur: Int) {
    P1080(1080),
    P720(720),
    P576(576),
    P432(432);

    /** Sert aussi de nom à l'écran. */
    val code = "${hauteur}p"
}

/** @param rotation degrés horaires ajoutés à l'image droite : 0, 90, 180 ou 270 */
data class Reglages(
    val objectif: Objectif = Objectif.ARRIERE,
    val qualite: Qualite = Qualite.P720,
    val rotation: Int = 0,
    val miroir: Boolean = false,
)

enum class ErreurCamera(val code: String) {
    PERMISSION("permission"),
    OCCUPEE("occupee"),
    ABSENTE("absente"),
    PANNE("panne"),
}

data class Video(val largeur: Int, val hauteur: Int, val codec: String, val reduite: Boolean)

data class EtatMoteur(
    val ouverte: Boolean = false,
    val erreur: ErreurCamera? = null,
    val video: Video? = null,
)

/** Destination de la vidéo encodée. */
interface Destination {
    fun format(codec: Int, largeur: Int, hauteur: Int, configuration: ByteArray)

    /** Renvoie faux quand une image clé est attendue. */
    fun image(horodatageUs: Long, cle: Boolean, donnees: ByteBuffer): Boolean
}

/**
 * Caméra, rendu et encodeur. Tout se passe sur un seul fil, sauf la lecture de l'encodeur.
 *
 * La qualité baisse d'un palier quand l'encodeur refuse une taille, ne produit rien ou ralentit la
 * caméra. Sans encodeur utilisable, le téléphone envoie des JPEG.
 */
class Moteur(private val contexte: Context, private val surEtat: (EtatMoteur) -> Unit) {
    private val fil = HandlerThread("moteur").apply { start() }
    private val poignee = Handler(fil.looper)
    private val gestionnaire = contexte.getSystemService(Context.CAMERA_SERVICE) as CameraManager

    private var rendu: Rendu? = null
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var sortieCamera: Surface? = null
    private var source: Source? = null
    private var ouverture = 0
    private var voulue = false
    private var reglages = Reglages()
    private var tailleCamera: Size? = null
    private var etat = EtatMoteur()

    private var apercuLargeur = 0
    private var apercuHauteur = 0
    private var quartsAffichage = 0
    private var torche = false
    private var ficheOuverte: CameraCharacteristics? = null

    @Volatile
    private var destination: Destination? = null
    private var encodeur: Encodeur? = null
    private var paliers: List<Palier> = emptyList()
    private var palier = 0

    /** Palier atteint après des échecs, par objectif et qualité : évite de tout réessayer. */
    private val paliersConnus = HashMap<Pair<Objectif, Qualite>, Int>()

    private var imagesSoumises = 0

    @Volatile
    private var imagesSorties = 0
    private var depuis = 0L
    private var tempsEncodeur = 0L
    private var derniereJpeg = 0L

    private class Palier(val nom: String?, val largeur: Int, val hauteur: Int)

    fun objectifsPresents(): List<Objectif> = try {
        val faces = gestionnaire.cameraIdList.map {
            gestionnaire.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING)
        }
        Objectif.entries.filter { it.facing in faces }
    } catch (_: CameraAccessException) {
        emptyList()
    } catch (_: IllegalArgumentException) {
        emptyList()
    }

    /** Le 1080p n'est proposé que si la caméra et l'encodeur l'acceptent tous les deux. */
    fun qualitesPossibles(objectif: Objectif): List<Qualite> {
        val pleine = try {
            trouver(objectif)?.let { (_, fiche) ->
                val taille = choisirTaille(fiche, Qualite.P1080.hauteur)
                val camera = taille.height >= Qualite.P1080.hauteur && large(taille)
                val encodeur = Encodeur.accepte(1920, 1080)
                Log.i(TAG, "1080p, ${objectif.code} : caméra $taille, encodeur $encodeur")
                camera && encodeur
            } ?: false
        } catch (e: CameraAccessException) {
            Log.w(TAG, "qualités de la caméra", e)
            false
        } catch (e: IllegalArgumentException) {
            Log.w(TAG, "qualités de la caméra", e)
            false
        }
        return Qualite.entries.filter { it != Qualite.P1080 || pleine }
    }

    fun ouvrir(nouveaux: Reglages) = poignee.post {
        val anciens = reglages
        reglages = nouveaux
        // Une qualité choisie de nouveau mérite un nouvel essai : le ralentissement a pu passer.
        if (nouveaux.qualite != anciens.qualite) paliersConnus -= nouveaux.objectif to nouveaux.qualite
        if (!voulue || nouveaux.objectif != anciens.objectif || autreTaille()) {
            voulue = true
            fermerCamera()
            ouvrirCamera()
        } else if (nouveaux.qualite != anciens.qualite) {
            relancerEncodeur()
        }
    }

    private fun autreTaille(): Boolean = try {
        val fiche = trouver(reglages.objectif)?.second
        fiche != null && tailleCamera != null && choisirTaille(fiche, hauteurUtile()) != tailleCamera
    } catch (_: CameraAccessException) {
        false
    } catch (_: IllegalArgumentException) {
        false
    }

    /** Tournée d'un quart de tour, l'image est recadrée : il faut partir de plus de détails. */
    private fun hauteurUtile() =
        if (reglages.rotation % 180 != 0) Qualite.P1080.hauteur else reglages.qualite.hauteur

    private fun trouver(objectif: Objectif): Pair<String, CameraCharacteristics>? =
        gestionnaire.cameraIdList.asSequence()
            .map { it to gestionnaire.getCameraCharacteristics(it) }
            .firstOrNull { (_, fiche) -> fiche.get(CameraCharacteristics.LENS_FACING) == objectif.facing }

    fun fermer() = poignee.post {
        voulue = false
        fermerCamera()
        changer(EtatMoteur())
    }

    fun definirApercu(surface: Surface, largeur: Int, hauteur: Int) = poignee.post {
        apercuLargeur = largeur
        apercuHauteur = hauteur
        obtenirRendu()?.definirApercu(surface)
    }

    /** Attend la fin du dessin en cours : la surface n'est plus utilisable ensuite. */
    fun retirerApercu() {
        val fini = CountDownLatch(1)
        poignee.post {
            rendu?.definirApercu(null)
            fini.countDown()
        }
        fini.await(2, TimeUnit.SECONDS)
    }

    /** @param rotationAffichage valeur de `Display.getRotation()` */
    fun orienter(rotationAffichage: Int) = poignee.post { quartsAffichage = (4 - rotationAffichage) % 4 }

    fun diffuser(vers: Destination?) = poignee.post {
        if (vers === destination) return@post
        destination = vers
        arreterEncodeur()
        if (vers != null && session != null) relancerEncodeur() else changer(etat.copy(video = null))
    }

    fun demanderImageCle() = poignee.post { encodeur?.demanderImageCle() }

    fun flashDisponible(objectif: Objectif = reglages.objectif): Boolean = try {
        trouver(objectif)?.second?.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
    } catch (_: CameraAccessException) {
        false
    } catch (_: IllegalArgumentException) {
        false
    }

    fun reglerTorche(allumee: Boolean) = poignee.post {
        torche = allumee && flashDisponible()
        relancerApercu()
    }

    private fun relancerApercu() {
        val appareil = camera ?: return
        val session = session ?: return
        val surface = sortieCamera ?: return
        val fiche = ficheOuverte ?: return
        try {
            session.setRepeatingRequest(requete(appareil, fiche, surface), null, poignee)
        } catch (e: CameraAccessException) {
            Log.w(TAG, "torche", e)
        } catch (e: IllegalStateException) {
            Log.w(TAG, "torche", e)
        }
    }

    /** Capture l'aperçu courant en JPEG, pour le mode Photo. */
    fun prendrePhoto(suite: (ByteArray?) -> Unit) = poignee.post {
        val rendu = rendu
        val source = source
        val taille = tailleCamera
        if (rendu == null || source == null || session == null || taille == null) {
            suite(null)
            return@post
        }
        val versNaturel = Orientation.sortieVersNaturel(
            source, quartsAffichage, reglages.rotation, reglages.miroir,
        )
        val largeur = if (reglages.rotation % 180 == 0) taille.width else taille.height
        val hauteur = if (reglages.rotation % 180 == 0) taille.height else taille.width
        suite(rendu.dessinerJpeg(largeur.coerceAtLeast(2), hauteur.coerceAtLeast(2), versNaturel))
    }

    fun liberer() = poignee.post {
        voulue = false
        destination = null
        fermerCamera()
        rendu?.liberer()
        rendu = null
        fil.quitSafely()
    }

    private fun obtenirRendu(): Rendu? {
        rendu?.let { return it }
        return try {
            Rendu().also {
                it.texture.setOnFrameAvailableListener({ surImage() }, poignee)
                rendu = it
            }
        } catch (e: IllegalStateException) {
            Log.e(TAG, "OpenGL indisponible", e)
            changer(EtatMoteur(erreur = ErreurCamera.PANNE))
            null
        }
    }

    private fun changer(nouveau: EtatMoteur) {
        if (nouveau == etat) return
        etat = nouveau
        surEtat(nouveau)
    }

    // --- Caméra ---

    @SuppressLint("MissingPermission")
    private fun ouvrirCamera() {
        if (!voulue) return
        val rendu = obtenirRendu() ?: return
        val numero = ++ouverture
        try {
            val trouvee = trouver(reglages.objectif)
            if (trouvee == null) {
                changer(EtatMoteur(erreur = ErreurCamera.ABSENTE))
                return
            }
            val (identifiant, fiche) = trouvee
            val taille = choisirTaille(fiche, hauteurUtile())
            tailleCamera = taille
            rendu.texture.setDefaultBufferSize(taille.width, taille.height)
            source = Source(
                taille.width.toFloat() / taille.height,
                taille.height,
                fiche.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90,
                reglages.objectif == Objectif.AVANT,
            )
            Log.i(
                TAG,
                "caméra $identifiant ${taille.width}x${taille.height}, niveau " +
                    "${fiche.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL)}, capteur " +
                    "${fiche.get(CameraCharacteristics.SENSOR_ORIENTATION)}°",
            )
            gestionnaire.openCamera(identifiant, SuiviCamera(numero, fiche), poignee)
        } catch (e: SecurityException) {
            Log.w(TAG, "permission", e)
            changer(EtatMoteur(erreur = ErreurCamera.PERMISSION))
        } catch (e: CameraAccessException) {
            echouer(e)
        } catch (e: IllegalArgumentException) {
            echouer(e)
        }
    }

    private fun echouer(cause: Exception) {
        Log.w(TAG, "caméra", cause)
        val occupee = cause is CameraAccessException &&
            cause.reason in intArrayOf(
                CameraAccessException.CAMERA_IN_USE, CameraAccessException.MAX_CAMERAS_IN_USE,
            )
        reessayer(if (occupee) ErreurCamera.OCCUPEE else ErreurCamera.PANNE)
    }

    private fun reessayer(erreur: ErreurCamera) {
        fermerCamera()
        changer(EtatMoteur(erreur = erreur))
        val numero = ouverture
        poignee.postDelayed({ if (voulue && numero == ouverture) ouvrirCamera() }, 2000)
    }

    private inner class SuiviCamera(
        private val numero: Int,
        private val fiche: CameraCharacteristics,
    ) : CameraDevice.StateCallback() {
        override fun onOpened(ouverte: CameraDevice) {
            if (numero != ouverture || !voulue) {
                ouverte.close()
                return
            }
            camera = ouverte
            ficheOuverte = fiche
            try {
                creerSession(ouverte, fiche, numero)
            } catch (e: CameraAccessException) {
                echouer(e)
            } catch (e: IllegalStateException) {
                echouer(e)
            } catch (e: IllegalArgumentException) {
                echouer(e)
            }
        }

        override fun onDisconnected(perdue: CameraDevice) {
            perdue.close()
            if (numero == ouverture) reessayer(ErreurCamera.OCCUPEE)
        }

        override fun onError(perdue: CameraDevice, code: Int) {
            Log.w(TAG, "erreur caméra $code")
            perdue.close()
            if (numero != ouverture) return
            val occupee = code == ERROR_CAMERA_IN_USE || code == ERROR_MAX_CAMERAS_IN_USE
            reessayer(if (occupee) ErreurCamera.OCCUPEE else ErreurCamera.PANNE)
        }
    }

    // La méthode qui remplace celle-ci n'existe qu'à partir d'Android 9.
    @Suppress("DEPRECATION")
    private fun creerSession(appareil: CameraDevice, fiche: CameraCharacteristics, numero: Int) {
        val surface = Surface(rendu!!.texture)
        sortieCamera = surface
        val suivi = object : CameraCaptureSession.StateCallback() {
            override fun onConfigured(prete: CameraCaptureSession) {
                if (numero != ouverture) return
                session = prete
                try {
                    prete.setRepeatingRequest(requete(appareil, fiche, surface), null, poignee)
                } catch (e: CameraAccessException) {
                    echouer(e)
                    return
                } catch (e: IllegalStateException) {
                    echouer(e)
                    return
                }
                changer(EtatMoteur(ouverte = true))
                if (destination != null) relancerEncodeur()
            }

            override fun onConfigureFailed(ratee: CameraCaptureSession) {
                if (numero == ouverture) reessayer(ErreurCamera.PANNE)
            }
        }
        appareil.createCaptureSession(listOf(surface), suivi, poignee)
    }

    private fun requete(
        appareil: CameraDevice,
        fiche: CameraCharacteristics,
        surface: Surface,
    ): CaptureRequest {
        val requete = try {
            appareil.createCaptureRequest(CameraDevice.TEMPLATE_RECORD)
        } catch (_: IllegalArgumentException) {
            appareil.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
        }
        requete.addTarget(surface)
        requete.set(CaptureRequest.CONTROL_MODE, CameraMetadata.CONTROL_MODE_AUTO)
        choisirCadence(fiche)?.let { requete.set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it) }
        val nettetes = fiche.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES) ?: IntArray(0)
        listOf(
            CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO,
            CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_PICTURE,
        ).firstOrNull { it in nettetes }?.let { requete.set(CaptureRequest.CONTROL_AF_MODE, it) }
        if (fiche.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true) {
            requete.set(
                CaptureRequest.FLASH_MODE,
                if (torche) CameraMetadata.FLASH_MODE_TORCH else CameraMetadata.FLASH_MODE_OFF,
            )
        }
        return requete.build()
    }

    /** 30 images par seconde au plus, en laissant la cadence descendre quand la lumière manque. */
    private fun choisirCadence(fiche: CameraCharacteristics): Range<Int>? {
        val plages = fiche.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
            ?: return null
        // D'anciens téléphones comptent en millièmes d'image par seconde.
        fun ips(valeur: Int) = if (valeur >= 1000) valeur / 1000 else valeur
        return plages.filter { ips(it.upper) <= 30 }
            .maxWithOrNull(compareBy({ ips(it.upper) }, { -abs(ips(it.lower) - 15) }))
    }

    private fun large(t: Size) = abs(t.width.toFloat() / t.height - 16f / 9f) < 0.05f

    /** La plus petite taille qui atteint [hauteur], en 16/9 si possible, sinon la plus grande. */
    private fun choisirTaille(fiche: CameraCharacteristics, hauteur: Int): Size {
        val tailles = fiche.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?.getOutputSizes(SurfaceTexture::class.java)?.toList().orEmpty()
        if (tailles.isEmpty()) return Size(640, 480)
        val permises = tailles.filter { it.height <= HAUTEUR_CAMERA_MAX }
        val larges = permises.filter(::large)
        fun suffisante(parmi: List<Size>, minimum: Int) =
            parmi.filter { it.height >= minimum }.minByOrNull { it.width * it.height }
        return suffisante(larges, maxOf(hauteur, HAUTEUR_CAMERA))
            ?: suffisante(larges, HAUTEUR_CAMERA)
            ?: suffisante(permises, HAUTEUR_CAMERA)
            ?: permises.maxByOrNull { it.width * it.height }
            ?: tailles.minBy { it.width * it.height }
    }

    private fun fermerCamera() {
        ouverture++
        arreterEncodeur()
        session = null
        try {
            camera?.close()
        } catch (e: RuntimeException) {
            Log.w(TAG, "fermeture de la caméra", e)
        }
        camera = null
        ficheOuverte = null
        sortieCamera?.release()
        sortieCamera = null
        source = null
        tailleCamera = null
    }

    // --- Images ---

    private fun surImage() {
        val rendu = rendu ?: return
        rendu.recevoir()
        val source = source ?: return
        if (session == null) return
        val maintenant = System.nanoTime()
        val versNaturel = Orientation.sortieVersNaturel(
            source, quartsAffichage, reglages.rotation, reglages.miroir,
        )
        encodeur?.let { actuel ->
            val accepte = rendu.dessinerEncodeur(actuel.largeur, actuel.hauteur, versNaturel, maintenant)
            tempsEncodeur += System.nanoTime() - maintenant
            imagesSoumises++
            surveiller(accepte)
        } ?: envoyerJpeg(rendu, versNaturel, maintenant)
        rendu.dessinerApercu(source, apercuLargeur, apercuHauteur, versNaturel)
    }

    private fun envoyerJpeg(rendu: Rendu, versNaturel: FloatArray, maintenant: Long) {
        val vers = destination ?: return
        val choisi = paliers.getOrNull(palier)?.takeIf { it.nom == null } ?: return
        if (maintenant - derniereJpeg < INTERVALLE_JPEG_NS) return
        derniereJpeg = maintenant
        val donnees = rendu.dessinerJpeg(choisi.largeur, choisi.hauteur, versNaturel)
        vers.image(maintenant / 1000, true, ByteBuffer.wrap(donnees))
    }

    /** Passe au palier suivant si l'encodeur se tait ou retient la caméra trop longtemps. */
    private fun surveiller(accepte: Boolean) {
        val ecoule = SystemClock.elapsedRealtime() - depuis
        if (!accepte) {
            baisser("l'encodeur refuse les images")
        } else if (ecoule >= PERIODE_SURVEILLANCE_MS) {
            val moyenneMs = tempsEncodeur / 1_000_000 / imagesSoumises.coerceAtLeast(1)
            if (imagesSorties == 0) {
                baisser("aucune image encodée")
            } else if (moyenneMs > ATTENTE_ENCODEUR_MAX_MS || imagesSorties < imagesSoumises * 2 / 3) {
                baisser("$moyenneMs ms par image, $imagesSorties sorties pour $imagesSoumises")
            }
            remettreCompteurs()
        }
    }

    private fun remettreCompteurs() {
        depuis = SystemClock.elapsedRealtime()
        tempsEncodeur = 0
        imagesSoumises = 0
        imagesSorties = 0
    }

    // --- Encodeur ---

    private fun relancerEncodeur() {
        arreterEncodeur()
        val source = source ?: return
        if (destination == null || session == null) return
        val seizeNeuviemes = abs(source.rapport - 16f / 9f) < 0.05f
        // Agrandir l'image de la caméra n'apporterait rien.
        val plafond = minOf(reglages.qualite.hauteur, source.hauteur)
        val hauteurs = (if (seizeNeuviemes) HAUTEURS else HAUTEURS_4_3).filter { it <= plafond }
        fun largeur(hauteur: Int) = if (seizeNeuviemes) hauteur * 16 / 9 else hauteur * 4 / 3
        paliers = Encodeur.disponibles().flatMap { nom ->
            hauteurs.map { Palier(nom, largeur(it), it) }
        } + Palier(null, largeur(HAUTEUR_JPEG), HAUTEUR_JPEG)
        palier = paliersConnus[reglages.objectif to reglages.qualite] ?: 0
        demarrerPalier()
    }

    private fun baisser(raison: String) {
        Log.w(TAG, "palier suivant : $raison")
        arreterEncodeur()
        if (palier < paliers.lastIndex) palier++
        demarrerPalier()
        paliersConnus[reglages.objectif to reglages.qualite] = palier
    }

    private fun demarrerPalier() {
        val rendu = rendu ?: return
        while (true) {
            val essai = paliers[palier]
            if (essai.nom == null) {
                Log.i(TAG, "envoi en JPEG")
                destination?.format(Protocole.CODEC_JPEG, essai.largeur, essai.hauteur, ByteArray(0))
                annoncer(essai, "jpeg")
                return
            }
            val ouvert = Encodeur.ouvrir(essai.nom, essai.largeur, essai.hauteur, sortie)
            if (ouvert != null) {
                if (rendu.definirEncodeur(ouvert.surface)) {
                    encodeur = ouvert
                    remettreCompteurs()
                    annoncer(essai, "h264")
                    return
                }
                ouvert.arreter()
            }
            palier++
        }
    }

    private fun annoncer(essai: Palier, codec: String) {
        changer(
            etat.copy(
                video = Video(
                    essai.largeur, essai.hauteur, codec, essai.hauteur < reglages.qualite.hauteur,
                ),
            ),
        )
    }

    private fun arreterEncodeur() {
        val ancien = encodeur ?: return
        encodeur = null
        rendu?.definirEncodeur(null)
        ancien.arreter()
    }

    private val sortie = object : Encodeur.Sortie {
        override fun configuration(encodeur: Encodeur, donnees: ByteArray) {
            destination?.format(Protocole.CODEC_H264, encodeur.largeur, encodeur.hauteur, donnees)
        }

        override fun image(encodeur: Encodeur, horodatageUs: Long, cle: Boolean, donnees: ByteBuffer) {
            imagesSorties++
            if (destination?.image(horodatageUs, cle, donnees) == false) {
                encodeur.demanderImageCle()
            }
        }

        override fun panne(encodeur: Encodeur) {
            poignee.post { if (this@Moteur.encodeur === encodeur) baisser("panne de l'encodeur") }
        }
    }

    private companion object {
        const val TAG = "FestiCam"
        const val HAUTEUR_CAMERA = 720

        /** Certains téléphones n'annoncent le 1080p qu'en 1920 x 1088. */
        const val HAUTEUR_CAMERA_MAX = 1088
        const val PERIODE_SURVEILLANCE_MS = 3000L
        const val ATTENTE_ENCODEUR_MAX_MS = 45L
        const val HAUTEUR_JPEG = 432
        const val INTERVALLE_JPEG_NS = 60_000_000L

        /** À part 1080, toutes multiples de 16 : d'anciens encodeurs exigent des blocs entiers. */
        val HAUTEURS = listOf(1080, 720, 576, 432, 288)
        val HAUTEURS_4_3 = listOf(720, 576, 480, 432, 288)
    }
}
