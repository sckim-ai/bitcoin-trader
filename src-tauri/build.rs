fn main() {
    #[cfg(feature = "tauri-app")]
    {
        tauri_build::build();
        link_windows_resource_into_tests();
    }
}

/// tauri-build는 앱 manifest(Common-Controls v6)가 든 Windows 리소스를
/// `rustc-link-arg-bins`로 **앱 바이너리에만** 링크한다. 테스트 실행 파일에는 manifest가
/// 없어 comctl32 v6 전용 엔트리를 못 찾고 STATUS_ENTRYPOINT_NOT_FOUND(0xc0000139)로
/// 즉시 종료됐다 → 같은 리소스를 테스트 타깃에도 링크한다.
/// (GNU 툴체인: libresource.a / MSVC: resource.lib)
/// lib 단위 테스트 실행 파일은 lib.rs의 test 전용 link 속성으로 같은 리소스를 링크한다.
#[cfg(feature = "tauri-app")]
fn link_windows_resource_into_tests() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // lib 단위 테스트는 tests 타깃이 아니라 위 지시가 안 먹는다 → lib.rs의
    // `#[cfg(test)] #[link(name = "resource")]`가 이 경로에서 찾는다.
    println!("cargo:rustc-link-search=native={}", out.display());
    for name in ["libresource.a", "resource.lib"] {
        let res = out.join(name);
        if res.exists() {
            println!("cargo:rustc-link-arg-tests={}", res.display());
        }
    }
}
