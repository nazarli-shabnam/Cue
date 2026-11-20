//! Windows Credential Manager (generic credentials). Secrets never touch files, argv or logs.
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn set(target: &str, secret: &str) -> Result<(), String> {
    let mut name = wide(target);
    let mut blob = secret.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| format!("cannot save to Credential Manager: {e}"))
}

pub fn get(target: &str) -> Option<String> {
    let name = wide(target);
    let mut out: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut out).ok()?;
        let c = &*out;
        let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        let s = String::from_utf8(bytes.to_vec()).ok();
        CredFree(out as *const _);
        s
    }
}

pub fn delete(target: &str) -> bool {
    let name = wide(target);
    unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_delete() {
        let t = format!("cue-test-{}", std::process::id());
        assert_eq!(get(&t), None);
        set(&t, "sk-test-value").unwrap();
        assert_eq!(get(&t).as_deref(), Some("sk-test-value"));
        set(&t, "second").unwrap(); // overwrite
        assert_eq!(get(&t).as_deref(), Some("second"));
        assert!(delete(&t));
        assert_eq!(get(&t), None);
        assert!(!delete(&t));
    }
}
