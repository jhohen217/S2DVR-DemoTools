fn main() {
	#[cfg(windows)]
	{
		// `winresource` populates ProductName, FileDescription, and version fields from Cargo.toml.
		let mut res = winresource::WindowsResource::new();
		res.set("ProductName", "s2dvr-upgrade");
		res.set("OriginalFilename", "s2dvr-upgrade.exe");
		res.set("LegalCopyright", "Copyright (C) 2026 ChetdeJong (GPLv3+)");
		if let Err(err) = res.compile() {
			panic!("winresource failed: {err}");
		}
	}
}
