package fr.festicam.camera

import android.graphics.Bitmap
import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES20
import android.opengl.Matrix
import android.view.Surface
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer

/**
 * Reçoit la caméra dans une seule texture, puis la dessine à l'écran et dans l'encodeur.
 *
 * La caméra n'a ainsi qu'une sortie, ce que même les téléphones « LEGACY » savent faire, et
 * l'encodeur peut avoir une autre taille que la caméra. À n'utiliser que depuis un seul fil.
 */
class Rendu {
    private val affichage: EGLDisplay
    private val contexte: EGLContext
    private val configuration: EGLConfig
    private val vide: EGLSurface
    private val programme: Int
    private val uTexture: Int
    private val aPosition: Int
    private val nomTexture: Int
    private val matriceCamera = FloatArray(16)
    private val matrice = FloatArray(16)

    val texture: SurfaceTexture

    private var apercu: EGLSurface? = null
    private var encodeur: EGLSurface? = null
    private var tampon: TamponImage? = null

    init {
        affichage = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        val version = IntArray(2)
        check(EGL14.eglInitialize(affichage, version, 0, version, 1)) { "eglInitialize" }
        configuration = choisirConfiguration(true) ?: choisirConfiguration(false)
            ?: error("aucune configuration EGL")
        contexte = EGL14.eglCreateContext(
            affichage, configuration, EGL14.EGL_NO_CONTEXT,
            intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE), 0,
        )
        check(contexte != EGL14.EGL_NO_CONTEXT) { "eglCreateContext" }
        vide = EGL14.eglCreatePbufferSurface(
            affichage, configuration,
            intArrayOf(EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE), 0,
        )
        activer(vide)

        programme = creerProgramme()
        uTexture = GLES20.glGetUniformLocation(programme, "uTexture")
        aPosition = GLES20.glGetAttribLocation(programme, "aPosition")
        val noms = IntArray(1)
        GLES20.glGenTextures(1, noms, 0)
        nomTexture = noms[0]
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, nomTexture)
        for ((parametre, valeur) in listOf(
            GLES20.GL_TEXTURE_MIN_FILTER to GLES20.GL_LINEAR,
            GLES20.GL_TEXTURE_MAG_FILTER to GLES20.GL_LINEAR,
            GLES20.GL_TEXTURE_WRAP_S to GLES20.GL_CLAMP_TO_EDGE,
            GLES20.GL_TEXTURE_WRAP_T to GLES20.GL_CLAMP_TO_EDGE,
        )) {
            GLES20.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, parametre, valeur)
        }
        texture = SurfaceTexture(nomTexture)
    }

    private fun choisirConfiguration(enregistrable: Boolean): EGLConfig? {
        val attributs = mutableListOf(
            EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8,
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT or EGL14.EGL_PBUFFER_BIT,
        )
        if (enregistrable) attributs += listOf(EGL_RECORDABLE_ANDROID, 1)
        attributs += EGL14.EGL_NONE
        val trouvees = arrayOfNulls<EGLConfig>(1)
        val nombre = IntArray(1)
        val ok = EGL14.eglChooseConfig(
            affichage, attributs.toIntArray(), 0, trouvees, 0, 1, nombre, 0,
        )
        return if (ok && nombre[0] > 0) trouvees[0] else null
    }

    private fun activer(surface: EGLSurface) {
        check(EGL14.eglMakeCurrent(affichage, surface, surface, contexte)) {
            "eglMakeCurrent ${EGL14.eglGetError()}"
        }
    }

    private fun creerSurface(surface: Surface): EGLSurface? {
        val creee = try {
            EGL14.eglCreateWindowSurface(affichage, configuration, surface, intArrayOf(EGL14.EGL_NONE), 0)
        } catch (_: IllegalArgumentException) {
            null
        }
        return creee?.takeIf { it != EGL14.EGL_NO_SURFACE }
    }

    fun definirApercu(surface: Surface?) {
        activer(vide)
        apercu?.let { EGL14.eglDestroySurface(affichage, it) }
        apercu = surface?.let(::creerSurface)
        apercu?.let {
            // L'écran ne doit jamais faire attendre l'encodeur.
            activer(it)
            EGL14.eglSwapInterval(affichage, 0)
            activer(vide)
        }
    }

    fun definirEncodeur(surface: Surface?): Boolean {
        activer(vide)
        encodeur?.let { EGL14.eglDestroySurface(affichage, it) }
        encodeur = surface?.let(::creerSurface)
        return surface == null || encodeur != null
    }

    /** Prend la dernière image de la caméra. */
    fun recevoir() {
        activer(vide)
        texture.updateTexImage()
        texture.getTransformMatrix(matriceCamera)
    }

    fun dessinerApercu(source: Source, largeur: Int, hauteur: Int, quartsDeTour: Int) {
        val surface = apercu ?: return
        if (largeur <= 0 || hauteur <= 0) return
        if (!EGL14.eglMakeCurrent(affichage, surface, surface, contexte)) return
        val portrait = source.naturelEnHauteur xor (quartsDeTour % 2 != 0)
        val rapport = if (portrait) 1f / source.rapport else source.rapport
        val l: Int
        val h: Int
        if (largeur / rapport <= hauteur) {
            l = largeur
            h = (largeur / rapport).toInt()
        } else {
            h = hauteur
            l = (hauteur * rapport).toInt()
        }
        GLES20.glClearColor(0.086f, 0.094f, 0.114f, 1f)
        GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
        dessiner((largeur - l) / 2, (hauteur - h) / 2, l, h, Orientation.sortieVersNaturel(quartsDeTour))
        EGL14.eglSwapBuffers(affichage, surface)
    }

    /** Renvoie faux si l'encodeur n'accepte plus d'image. */
    fun dessinerEncodeur(source: Source, largeur: Int, hauteur: Int, horodatageNs: Long): Boolean {
        val surface = encodeur ?: return false
        if (!EGL14.eglMakeCurrent(affichage, surface, surface, contexte)) return false
        dessiner(0, 0, largeur, hauteur, Orientation.envoiVersNaturel(source))
        EGLExt.eglPresentationTimeANDROID(affichage, surface, horodatageNs)
        return EGL14.eglSwapBuffers(affichage, surface)
    }

    /** Voie de secours sans encodeur vidéo : relit l'image et la compresse en JPEG. */
    fun dessinerJpeg(source: Source, largeur: Int, hauteur: Int): ByteArray {
        activer(vide)
        val cible = tampon?.takeIf { it.largeur == largeur && it.hauteur == hauteur }
            ?: TamponImage(largeur, hauteur).also {
                tampon?.liberer()
                tampon = it
            }
        GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, cible.cadre)
        // glReadPixels lit de bas en haut, un Bitmap de haut en bas.
        dessiner(0, 0, largeur, hauteur, Orientation.retourner(Orientation.envoiVersNaturel(source)))
        cible.pixels.rewind()
        GLES20.glReadPixels(
            0, 0, largeur, hauteur, GLES20.GL_RGBA, GLES20.GL_UNSIGNED_BYTE, cible.pixels,
        )
        GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
        cible.pixels.rewind()
        cible.image.copyPixelsFromBuffer(cible.pixels)
        val sortie = ByteArrayOutputStream(64 * 1024)
        cible.image.compress(Bitmap.CompressFormat.JPEG, 70, sortie)
        return sortie.toByteArray()
    }

    private fun dessiner(x: Int, y: Int, largeur: Int, hauteur: Int, versNaturel: FloatArray) {
        Matrix.multiplyMM(matrice, 0, matriceCamera, 0, versNaturel, 0)
        GLES20.glViewport(x, y, largeur, hauteur)
        GLES20.glUseProgram(programme)
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, nomTexture)
        GLES20.glUniformMatrix4fv(uTexture, 1, false, matrice, 0)
        GLES20.glEnableVertexAttribArray(aPosition)
        GLES20.glVertexAttribPointer(aPosition, 2, GLES20.GL_FLOAT, false, 0, COINS)
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
    }

    fun liberer() {
        activer(vide)
        tampon?.liberer()
        texture.release()
        EGL14.eglMakeCurrent(
            affichage, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT,
        )
        apercu?.let { EGL14.eglDestroySurface(affichage, it) }
        encodeur?.let { EGL14.eglDestroySurface(affichage, it) }
        EGL14.eglDestroySurface(affichage, vide)
        EGL14.eglDestroyContext(affichage, contexte)
        EGL14.eglReleaseThread()
    }

    private class TamponImage(val largeur: Int, val hauteur: Int) {
        private val texture: Int
        val cadre: Int
        val pixels: ByteBuffer =
            ByteBuffer.allocateDirect(largeur * hauteur * 4).order(ByteOrder.nativeOrder())
        val image: Bitmap = Bitmap.createBitmap(largeur, hauteur, Bitmap.Config.ARGB_8888)

        init {
            val nom = IntArray(1)
            GLES20.glGenTextures(1, nom, 0)
            texture = nom[0]
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, texture)
            GLES20.glTexImage2D(
                GLES20.GL_TEXTURE_2D, 0, GLES20.GL_RGBA, largeur, hauteur, 0,
                GLES20.GL_RGBA, GLES20.GL_UNSIGNED_BYTE, null,
            )
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
            GLES20.glGenFramebuffers(1, nom, 0)
            cadre = nom[0]
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, cadre)
            GLES20.glFramebufferTexture2D(
                GLES20.GL_FRAMEBUFFER, GLES20.GL_COLOR_ATTACHMENT0, GLES20.GL_TEXTURE_2D, texture, 0,
            )
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0)
        }

        fun liberer() {
            GLES20.glDeleteFramebuffers(1, intArrayOf(cadre), 0)
            GLES20.glDeleteTextures(1, intArrayOf(texture), 0)
            image.recycle()
        }
    }

    private companion object {
        const val EGL_RECORDABLE_ANDROID = 0x3142

        val COINS: FloatBuffer = ByteBuffer.allocateDirect(32).order(ByteOrder.nativeOrder())
            .asFloatBuffer().put(floatArrayOf(-1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f))
            .also { it.rewind() }

        const val SOMMETS = """
            attribute vec2 aPosition;
            uniform mat4 uTexture;
            varying vec2 vTexture;
            void main() {
                gl_Position = vec4(aPosition, 0.0, 1.0);
                vTexture = (uTexture * vec4(aPosition * 0.5 + 0.5, 0.0, 1.0)).xy;
            }
        """

        const val PIXELS = """
            #extension GL_OES_EGL_image_external : require
            precision mediump float;
            varying highp vec2 vTexture;
            uniform samplerExternalOES sCamera;
            void main() { gl_FragColor = vec4(texture2D(sCamera, vTexture).rgb, 1.0); }
        """

        fun compiler(genre: Int, source: String): Int {
            val nuanceur = GLES20.glCreateShader(genre)
            GLES20.glShaderSource(nuanceur, source.trimIndent())
            GLES20.glCompileShader(nuanceur)
            val ok = IntArray(1)
            GLES20.glGetShaderiv(nuanceur, GLES20.GL_COMPILE_STATUS, ok, 0)
            check(ok[0] != 0) { GLES20.glGetShaderInfoLog(nuanceur) }
            return nuanceur
        }

        fun creerProgramme(): Int {
            val programme = GLES20.glCreateProgram()
            GLES20.glAttachShader(programme, compiler(GLES20.GL_VERTEX_SHADER, SOMMETS))
            GLES20.glAttachShader(programme, compiler(GLES20.GL_FRAGMENT_SHADER, PIXELS))
            GLES20.glLinkProgram(programme)
            val ok = IntArray(1)
            GLES20.glGetProgramiv(programme, GLES20.GL_LINK_STATUS, ok, 0)
            check(ok[0] != 0) { GLES20.glGetProgramInfoLog(programme) }
            return programme
        }
    }
}
