/* Disposable QA bridge ONLY; does not change the ATOM DB engine or JNI SDK. */
#include <jni.h>
#include "atomdb.h"
JNIEXPORT jintArray JNICALL
Java_org_mratom_atomdbqa_runtime61116092_MainActivity_nativeCapabilities(
        JNIEnv *env, jclass cls) {
    (void)cls;
    jint values[3] = {(jint)atomdb_abi_version(),
                      (jint)atomdb_remote_capability(),
                      (jint)atomdb_managed_capability()};
    jintArray out = (*env)->NewIntArray(env, 3);
    if (out != NULL) (*env)->SetIntArrayRegion(env, out, 0, 3, values);
    return out;
}
