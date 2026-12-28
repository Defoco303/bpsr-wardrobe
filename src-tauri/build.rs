fn main() {
    // アイコンだけ変えたときも、exeに入れ直す
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build() }
