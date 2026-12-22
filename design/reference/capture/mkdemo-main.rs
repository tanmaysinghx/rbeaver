fn main() {
    let p = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    rbeaver_drivers::demo::create(&p).unwrap();
}
