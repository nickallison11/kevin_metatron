plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

android {
    namespace = "id.metatron.app"
    compileSdk { version = release(37) { minorApiLevel = 2 } }
    defaultConfig {
        applicationId = "id.metatron.app"
        minSdk = 26
        targetSdk = 37
        versionCode = 1
        versionName = "1.0"
        manifestPlaceholders["label"] = "metatron"
        // The dev backend and site until the app is released.
        buildConfigField("String", "API", "\"https://dev-api.metatron.id\"")
        buildConfigField("String", "WEB", "\"https://dev.metatron.id\"")
        // Kevin's dev number and bot (lib/kevinChannels.ts has the live ones).
        buildConfigField("String", "WHATSAPP", "\"https://wa.me/27818621473\"")
        buildConfigField("String", "TELEGRAM", "\"https://t.me/Kevinmetatron_dev_bot\"")
    }
    buildTypes {
        debug {
            // Another backend for tests: -PmetatronApi=http://10.0.2.2:8099
            // Installs as its own app, "metatron test", so the two sign-ins never mix.
            providers.gradleProperty("metatronApi").orNull?.let {
                buildConfigField("String", "API", "\"$it\"")
                applicationIdSuffix = ".test"
                manifestPlaceholders["label"] = "metatron test"
            }
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("androidx.browser:browser:1.10.0")
    implementation("com.google.firebase:firebase-messaging:26.0.3")
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.13.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
}
