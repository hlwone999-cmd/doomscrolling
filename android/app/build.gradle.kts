plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
}

/*
 * The app's logic and screens are Rust (../rust, on the Transcendence
 * framework). `cargo ndk` builds libtidemark.so into src/main/jniLibs and the
 * wry crate writes its Kotlin glue (WryActivity, RustWebView, ...) into
 * src/main/kotlin-wry; see scripts/build-rust.sh. Neither folder is committed.
 *
 * Release signing comes from the environment (CI secrets), so the signing
 * certificate - and its SHA-1/SHA-256 registered in Play Console - stays the
 * same as long as the same keystore is used:
 *   TIDEMARK_KEYSTORE           path to the .jks / .keystore file
 *   TIDEMARK_KEYSTORE_PASSWORD  store password
 *   TIDEMARK_KEY_ALIAS          key alias
 *   TIDEMARK_KEY_PASSWORD       key password (defaults to the store password)
 * Without them the release APK is signed with the debug key (for testing only).
 */
val keystorePath: String? = System.getenv("TIDEMARK_KEYSTORE")?.takeIf { it.isNotBlank() && file(it).exists() }

android {
    namespace = "app.tidemark"
    compileSdk = 35

    defaultConfig {
        // Public id: must stay app.tidemark (registered in Play Console).
        applicationId = "app.tidemark"
        minSdk = 26
        targetSdk = 35
        versionCode = System.getenv("TIDEMARK_VERSION_CODE")?.toIntOrNull() ?: 2
        versionName = "0.2.0"
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    signingConfigs {
        if (keystorePath != null) {
            create("release") {
                storeFile = file(keystorePath)
                storePassword = System.getenv("TIDEMARK_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("TIDEMARK_KEY_ALIAS")
                keyPassword = System.getenv("TIDEMARK_KEY_PASSWORD")?.takeIf { it.isNotEmpty() }
                    ?: System.getenv("TIDEMARK_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            val wryRules = file("src/main/kotlin-wry/proguard-wry.pro")
            if (wryRules.exists()) proguardFiles(wryRules)
            signingConfig = if (keystorePath != null) signingConfigs.getByName("release") else signingConfigs.getByName("debug")
        }
    }

    sourceSets {
        getByName("main") {
            java.srcDirs("src/main/java", "src/main/kotlin-wry")
            jniLibs.srcDirs("src/main/jniLibs")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    // The generated wry Logger reads BuildConfig.DEBUG.
    buildFeatures { buildConfig = true }

    packaging {
        jniLibs { useLegacyPackaging = false }
    }

    lint {
        // The generated wry sources are not ours to lint.
        checkGeneratedSources = false
        abortOnError = false
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.appcompat)
    implementation(libs.androidx.webkit)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.startup)
    implementation(libs.androidx.work.runtime)
}
