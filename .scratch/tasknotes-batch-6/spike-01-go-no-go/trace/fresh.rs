fn main() {
    let path = std::env::args().nth(1).unwrap();
    tasknotes_core::tasks::TaskStore::open(std::path::Path::new(&path)).unwrap();
}
