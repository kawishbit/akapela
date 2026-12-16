//! Android's runtime microphone permission. The manifest entry alone is not
//! enough since Android 6: the app has to ask, and the singer has to allow.
//! This is the only platform glue the native engine needs on Android; audio
//! itself goes through cpal (AAudio) like every other native platform.

use jni::{JavaVM, objects::JObject};

const RECORD_AUDIO: &str = "android.permission.RECORD_AUDIO";
const PERMISSION_GRANTED: i32 = 0;

fn with_activity<T>(f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> jni::errors::Result<T>) -> Result<T, String> {
    let context = ndk_context::android_context();
    // SAFETY: ndk-context hands out the process's JavaVM and the activity,
    // both valid for the life of the app.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    f(&mut env, &activity).map_err(|e| e.to_string())
}

/// Whether the singer has already allowed the microphone.
pub fn microphone_allowed() -> Result<bool, String> {
    with_activity(|env, activity| {
        let permission = env.new_string(RECORD_AUDIO)?;
        let result = env
            .call_method(activity, "checkSelfPermission", "(Ljava/lang/String;)I", &[(&permission).into()])?
            .i()?;
        Ok(result == PERMISSION_GRANTED)
    })
}

/// Shows the system prompt. Returns immediately; poll `microphone_allowed`.
pub fn request_microphone() -> Result<(), String> {
    with_activity(|env, activity| {
        let permission = env.new_string(RECORD_AUDIO)?;
        let permissions = env.new_object_array(1, "java/lang/String", &permission)?;
        env.call_method(activity, "requestPermissions", "([Ljava/lang/String;I)V", &[(&permissions).into(), 1.into()])?;
        Ok(())
    })
}

/// The app's private files directory (`Context.getFilesDir()`). The temp
/// directory Rust reports on Android is not writable by an app, so a Take is
/// saved here instead.
pub fn files_dir() -> Result<std::path::PathBuf, String> {
    with_activity(|env, activity| {
        let dir = env.call_method(activity, "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
        let path = env.call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?;
        let path: String = env.get_string(&path.into())?.into();
        Ok(std::path::PathBuf::from(path))
    })
}
