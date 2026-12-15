use std::{fs::File, io};

#[cfg(windows)]
fn links(file: &File) -> io::Result<u32> {
    use std::{mem::zeroed, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;
    // The file owns the borrowed handle for the entire call.
    unsafe {
        let mut info = zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.nNumberOfLinks)
    }
}

pub(super) fn single_link(file: &File) -> io::Result<bool> {
    #[cfg(windows)]
    return Ok(links(file)? == 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(file.metadata()?.nlink() == 1)
    }
    #[cfg(not(any(windows, unix)))]
    Err(io::Error::other("link checks unavailable"))
}
