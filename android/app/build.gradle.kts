plugins {
    id("com.android.application")
}

// Le numéro de compilation augmente à chaque push : Android refuse d'installer une version plus
// ancienne par-dessus une plus récente.
val numeroCompilation = System.getenv("NUMERO_COMPILATION")?.toIntOrNull() ?: 1

android {
    namespace = "fr.festicam.camera"
    compileSdk = 37

    defaultConfig {
        applicationId = "fr.festicam.camera"
        minSdk = 21
        targetSdk = 37
        versionCode = numeroCompilation
        versionName = "0.1.$numeroCompilation"
    }

    // La clé vient des secrets GitHub (voir CLE-DE-SIGNATURE.md). Sans elle, la clé de débogage
    // locale sert.
    val cle = System.getenv("CLE_ANDROID_FICHIER")
    signingConfigs {
        if (cle != null) {
            create("festicam") {
                storeFile = file(cle)
                storeType = "pkcs12"
                storePassword = System.getenv("CLE_ANDROID_MOT_DE_PASSE")
                keyAlias = System.getenv("CLE_ANDROID_ALIAS")
                keyPassword = System.getenv("CLE_ANDROID_MOT_DE_PASSE")
                // Android 5 et 6 ne lisent que la signature v1.
                enableV1Signing = true
                enableV2Signing = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.findByName("festicam") ?: signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        warningsAsErrors = false
        abortOnError = true
    }
}
