fn main() {
    let built = chrono::Local::now().format("%Y-%m-%d %H:%M %:z");
    println!("cargo:rustc-env=KURA_BUILD_TIME={built}");
}
