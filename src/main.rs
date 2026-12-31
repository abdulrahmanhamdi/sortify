mod cli;
mod config;
mod dedup;
mod error;
mod executor;
mod journal;
mod matcher;
mod watcher;

fn main() {
    println!("sortify v{}", env!("CARGO_PKG_VERSION"));
}
