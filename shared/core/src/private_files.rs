use anyhow::{ensure, Context, Result};
use std::{
    ffi::c_void,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
        },
        GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn check(success: i32) -> Result<()> {
    if success == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn current_user_sid() -> Result<String> {
    // Windows 返回的 SID 和描述符由 LocalFree 释放，令牌句柄交给 OwnedHandle。
    unsafe {
        let mut token = null_mut();
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        let token = OwnedHandle::from_raw_handle(token);
        let mut size = 0;
        GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
        ensure!(size > 0, "无法读取当前用户令牌");
        // 使用 usize 缓冲保证 TOKEN_USER 结构体对齐。
        let mut buffer = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ))?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut sid = null_mut();
        check(ConvertSidToStringSidW(user.User.Sid, &mut sid))?;
        let _allocation = LocalAllocation(sid.cast());
        let mut length = 0;
        while *sid.add(length) != 0 {
            length += 1;
        }
        Ok(String::from_utf16(std::slice::from_raw_parts(sid, length))?)
    }
}

pub fn restrict_to_current_user(path: &Path, directory: bool) -> Result<()> {
    let sid = current_user_sid()?;
    let inheritance = if directory { "OICI" } else { "" };
    let sddl: Vec<u16> = format!("D:P(A;{inheritance};FA;;;{sid})")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    ensure!(!path[..path.len() - 1].contains(&0), "配置路径包含空字符");
    unsafe {
        let mut descriptor = null_mut();
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
        let _allocation = LocalAllocation(descriptor);
        let mut acl = null_mut();
        let mut present = 0;
        let mut defaulted = 0;
        check(GetSecurityDescriptorDacl(
            descriptor,
            &mut present,
            &mut acl,
            &mut defaulted,
        ))?;
        ensure!(present != 0 && !acl.is_null(), "配置访问权限无效");
        let status = SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null_mut(),
        );
        if status != 0 {
            return Err(std::io::Error::from_raw_os_error(status as i32))
                .context("无法保护配置文件访问权限");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW,
    };

    fn descriptor(path: &Path) -> String {
        let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            let mut descriptor = null_mut();
            assert_eq!(
                GetNamedSecurityInfoW(
                    path.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    &mut descriptor
                ),
                0
            );
            let _descriptor = LocalAllocation(descriptor);
            let mut text = null_mut();
            let mut length = 0;
            check(ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                &mut length,
            ))
            .unwrap();
            let _text = LocalAllocation(text.cast());
            String::from_utf16(std::slice::from_raw_parts(text, length as usize - 1)).unwrap()
        }
    }

    #[test]
    fn identity_and_atomic_replacements_keep_only_current_user_access() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("配置");
        let original = crate::identity::Identity::load(&config).unwrap();
        let sid = current_user_sid().unwrap();
        for path in [&config, &config.join("identity.json")] {
            let acl = descriptor(path);
            assert!(acl.starts_with("D:P"));
            assert_eq!(acl.matches("(A;").count(), 1);
            assert!(acl.contains(&sid));
        }
        let settings = config.join("settings.json");
        for value in [1, 2] {
            crate::identity::atomic_json(&settings, &value).unwrap();
            let acl = descriptor(&settings);
            assert!(acl.starts_with("D:P"));
            assert_eq!(acl.matches("(A;").count(), 1);
            assert!(acl.contains(&sid));
        }
        let reopened = crate::identity::Identity::load(&config).unwrap();
        assert_eq!(reopened.id, original.id);
    }
}
