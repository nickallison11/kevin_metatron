# metatron for Android

Kotlin and Jetpack Compose, the same screens as `ios/`. Uses the dev backend until release.

Tools (Homebrew): `openjdk@21`, `android-commandlinetools`. SDK path goes in `local.properties` (`sdk.dir=/opt/homebrew/share/android-commandlinetools`).

- Build: `JAVA_HOME=/opt/homebrew/opt/openjdk@21 ./gradlew assembleDebug`
- Another backend: add `-PmetatronApi=http://10.0.2.2:8099` (10.0.2.2 is this computer, seen from the emulator)
- Notifications: Firebase project `metatron-a1539` (its values are in `Push.kt`); the server needs `FIREBASE_KEY_FILE`
- Emulator: `/opt/homebrew/share/android-commandlinetools/emulator/emulator -avd metatron`
