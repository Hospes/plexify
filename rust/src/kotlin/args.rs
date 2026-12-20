//! The command line as Kotlin/Native's `main` gets it.
//!
//! On Windows, the Kotlin binary's C runtime (MinGW-w64 on msvcrt.dll) splits the command line with msvcrt's
//! `__getmainargs`, which also expands `*` and `?` into the names of the files they match (quoted or not) and follows
//! msvcrt's own quoting rules (`""` inside quotes). So `plexify D:\Downloads\*.mkv D:\Library` gets one source per
//! file. Rust's `std::env::args` does neither, so this asks msvcrt.dll's wide twin, `__wgetmainargs`, for the same
//! split. (Kotlin's narrow call goes through the system code page; the wide one doesn't, see rust/MIGRATION.md.)
//!
//! On Linux the shell has already split the command line; the arguments are read as UTF-8.

/// The arguments, without the program's name. What isn't valid Unicode gets U+FFFD where it breaks it.
pub fn args() -> Vec<String> {
    #[cfg(windows)]
    if let Some(args) = msvcrt::main_args() {
        return args;
    }
    std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

#[cfg(windows)]
mod msvcrt {
    use std::ptr;

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    /// msvcrt's `_startupinfo`.
    #[repr(C)]
    struct StartupInfo {
        new_mode: i32,
    }

    /// `int __wgetmainargs(int *argc, wchar_t ***argv, wchar_t ***envp, int doWildCard, _startupinfo *startInfo)`.
    type GetMainArgs = unsafe extern "C" fn(
        *mut i32,
        *mut *mut *mut u16,
        *mut *mut *mut u16,
        i32,
        *mut StartupInfo,
    ) -> i32;

    /// msvcrt's split of this process's command line, wildcards expanded. `None` when msvcrt.dll can't give it.
    pub fn main_args() -> Option<Vec<String>> {
        let library: Vec<u16> = "msvcrt.dll\0".encode_utf16().collect();
        // SAFETY: the names are NUL-terminated; msvcrt.dll exports `__wgetmainargs` with the signature above, and the
        // argv it returns holds `argc` NUL-terminated wide strings that msvcrt never frees.
        unsafe {
            let module = LoadLibraryW(library.as_ptr());
            if module.is_null() {
                return None;
            }
            let function = GetProcAddress(module, c"__wgetmainargs".as_ptr().cast())?;
            let get_main_args: GetMainArgs = std::mem::transmute(function);
            let (mut argc, mut argv, mut envp) = (0, ptr::null_mut(), ptr::null_mut());
            let mut startup = StartupInfo { new_mode: 0 };
            if get_main_args(&mut argc, &mut argv, &mut envp, 1, &mut startup) != 0
                || argv.is_null()
            {
                return None;
            }
            Some(
                (1..argc.max(1) as usize)
                    .map(|index| {
                        let arg = *argv.add(index);
                        let length = (0..).take_while(|&offset| *arg.add(offset) != 0).count();
                        String::from_utf16_lossy(std::slice::from_raw_parts(arg, length))
                    })
                    .collect(),
            )
        }
    }
}
