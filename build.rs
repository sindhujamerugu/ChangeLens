/// build.rs — Windows MSVC linker fix for libgit2-sys
///
/// libgit2 uses several Windows security/registry/crypto APIs that live in
/// advapi32.dll.  When building with the MSVC toolchain and the bundled
/// libgit2, the linker cannot locate advapi32.lib automatically because the
/// bundled cmake build does not emit the dependency.  We add it here.
///
/// This script does nothing on non-Windows targets — the `cfg` guards ensure
/// it is a no-op on Linux/macOS.
fn main() {
    // Only needed on Windows.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // advapi32: OpenProcessToken, CheckTokenMembership, CopySid, EqualSid,
        //           GetLengthSid, GetTokenInformation, IsValidSid,
        //           IsWellKnownSid, GetNamedSecurityInfoW,
        //           RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
        //           CryptAcquireContextA, CryptReleaseContext, CryptGenRandom,
        //           CryptGetHashParam, CryptCreateHash, CryptHashData,
        //           CryptDestroyHash
        println!("cargo:rustc-link-lib=advapi32");
    }
}
