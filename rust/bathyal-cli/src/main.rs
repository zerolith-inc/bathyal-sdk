use clap::Parser;

#[derive(Debug, Parser)]
#[command(name = "bathyal", version, about = "CLI for the Bathyal API")]
struct Cli {}

#[tokio::main]
async fn main() {
    let _cli = Cli::parse();
}
