#ifdef __ANDROID__
#include <jni.h>
#include "hzr_cpp.h"
#include <string>

namespace {

std::string jstr_to_std(JNIEnv* env, jstring js) {
    if (!js) return {};
    const char* chars = env->GetStringUTFChars(js, nullptr);
    if (!chars) return {};
    std::string out(chars);
    env->ReleaseStringUTFChars(js, chars);
    return out;
}

} /* namespace */

extern "C" {

JNIEXPORT jstring JNICALL
Java_com_quartz_launcher_HzrCppBridge_nativeVersion(JNIEnv* env, jclass /*clazz*/) {
    return env->NewStringUTF(hzr_cpp_version());
}

JNIEXPORT jstring JNICALL
Java_com_quartz_launcher_HzrCppBridge_nativeAssembleBundleClean(
    JNIEnv* env,
    jclass /*clazz*/,
    jstring bundlePath,
    jstring clientJar,
    jstring assetIndex,
    jstring objectsDir,
    jstring outDir)
{
    std::string bundle = jstr_to_std(env, bundlePath);
    std::string jar = jstr_to_std(env, clientJar);
    std::string idx = jstr_to_std(env, assetIndex);
    std::string obj = jstr_to_std(env, objectsDir);
    std::string out = jstr_to_std(env, outDir);

    hzr_assembled_stats_t stats{};
    char err[1024]{};
    int rc = hzr_cpp_assemble_bundle_clean(
        bundle.c_str(), jar.c_str(), idx.c_str(), obj.c_str(), out.c_str(),
        &stats, err, sizeof(err));
    if (rc != 0) {
        return env->NewStringUTF(err[0] ? err : "hzr_cpp_assemble_bundle_clean failed");
    }
    return nullptr; /* null indicates success */
}

JNIEXPORT jstring JNICALL
Java_com_quartz_launcher_HzrCppBridge_nativeVerifyResourceTree(
    JNIEnv* env,
    jclass /*clazz*/,
    jstring outDir)
{
    std::string out = jstr_to_std(env, outDir);
    hzr_verified_stats_t verified{};
    char err[1024]{};
    int rc = hzr_cpp_verify_resource_tree(out.c_str(), &verified, err, sizeof(err));
    if (rc != 0) {
        return env->NewStringUTF(err[0] ? err : "hzr_cpp_verify_resource_tree failed");
    }
    return nullptr;
}

JNIEXPORT jstring JNICALL
Java_com_quartz_launcher_HzrCppBridge_nativeWriteSunriseManifests(
    JNIEnv* env,
    jclass /*clazz*/,
    jstring outDir,
    jstring mcVersion)
{
    std::string out = jstr_to_std(env, outDir);
    std::string ver = jstr_to_std(env, mcVersion);
    char err[1024]{};
    int rc = hzr_cpp_write_sunrise_manifests_and_compat(out.c_str(), ver.c_str(), err, sizeof(err));
    if (rc != 0) {
        return env->NewStringUTF(err[0] ? err : "hzr_cpp_write_sunrise_manifests_and_compat failed");
    }
    return nullptr;
}

} /* extern "C" */
#endif
