plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.aimdb.mobile"
    compileSdk = 36
    defaultConfig { minSdk = 26 }
    // The JVM acceptance test compiles the same wrapper. The other two
    // directories are written by ../build-native.sh.
    sourceSets["main"].kotlin.srcDirs("../../kotlin/lib", "build/uniffi")
    sourceSets["main"].jniLibs.srcDir("build/jniLibs")
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin { jvmToolchain(17) }

dependencies {
    api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2")
    implementation("net.java.dev.jna:jna:5.17.0@aar")
}
