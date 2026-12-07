use std::{
    env::var,
    error::Error,
    fs::{self, OpenOptions},
    io::Write as _,
    path::Path,
    thread,
};

use reqwest::blocking::get;
use tauri_build::{Attributes, WindowsAttributes, build, try_build};

fn main() {
    if is_release_build() {
        let darkreader_handler =
            thread::spawn(|| darkreader().expect("下载 darkreader.js 脚本失败"));
        let public_suffix =
            thread::spawn(|| download_public_suffix().expect("下载 public_suffix_list.dat 失败"));
        darkreader_handler.join().unwrap();
        public_suffix.join().unwrap();
        println!("cargo:rerun-if-changed=./");
    } else {
        // 数据文件已被 gitignore：不存在时下载，失败则退回空占位保证 include_str! 可编译
        if !Path::new("assets/public_suffix_list.dat").exists() && download_public_suffix().is_err()
        {
            fs::create_dir_all("assets").expect("创建 assets 目录失败");
            fs::write("assets/public_suffix_list.dat", "")
                .expect("创建 public_suffix_list.dat 占位文件失败");
        }
    }

    // `cargo test --lib` 的 harness 二进制不会获得 tauri-build 以 winres 资源方式
    // 嵌入的 RT_MANIFEST（那只进 bin 目标），因此加载器会绑定旧版 comctl32 v5；
    // 而 tauri 依赖树（muda 的 common-controls-v6 特性）静态导入了 v6 专属的
    // TaskDialogIndirect，v5 的导出表里没有该入口点，进程启动时直接报
    // STATUS_ENTRYPOINT_NOT_FOUND（0xc0000139）。
    //
    // MSVC 下改为把 Common-Controls v6 声明交给链接器
    // （/MANIFEST:EMBED + /MANIFESTDEPENDENCY），使所有链接产物（bin 与
    // 测试 harness）都带 v6 清单；同时不再让 tauri-build 以 winres 资源嵌入
    // 清单，避免 bin 出现重复的 RT_MANIFEST。清单内容与 tauri-build 默认的
    // windows-app-manifest.xml 完全一致。
    let target = var("TARGET").unwrap_or_default();
    if target.contains("pc-windows-msvc") {
        let attrs =
            Attributes::default().windows_attributes(WindowsAttributes::new_without_app_manifest());
        try_build(attrs).expect("failed to run tauri build script");

        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' \
             name='Microsoft.Windows.Common-Controls' version='6.0.0.0' \
             processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    } else {
        build()
    }
}

fn darkreader() -> Result<(), Box<dyn Error>> {
    let darkreader: String = get("https://unpkg.com/darkreader@latest/darkreader.js")?.text()?;

    let mut darkreader_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open("js/darkreader.js")?;
    darkreader_file.write_all(darkreader.as_bytes())?;

    Ok(())
}

fn download_public_suffix() -> Result<(), Box<dyn Error>> {
    let public_suffix: String =
        get("https://publicsuffix.org/list/public_suffix_list.dat")?.text()?;

    fs::create_dir_all("assets")?;
    let mut dat_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open("assets/public_suffix_list.dat")?;
    dat_file.write_all(public_suffix.as_bytes())?;

    Ok(())
}

fn is_release_build() -> bool {
    var("PROFILE").is_ok_and(|p| p == "release")
}
