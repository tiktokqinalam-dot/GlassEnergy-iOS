//! Read a GLASS1 code from stdin, never command-line arguments or logs.
use std::io::{self, BufRead};
fn main() -> io::Result<()> {
    let mut code = String::new();
    io::stdin().lock().read_line(&mut code)?;
    let config = glass_energy::cloud::CloudConfig::parse(&code)?;
    let client = glass_energy::cloud::client(&config)?;
    if std::env::args().any(|x|x=="--history") {
        let h=glass_energy::cloud::fetch_history(&client,&config)?;
        println!("{}",serde_json::json!({"samples":h.samples.len(),"resolution_seconds":h.resolution_seconds}));return Ok(());
    }
    let body = glass_energy::cloud::fetch(&client, &config)?;
    println!(
        "{}",
        serde_json::json!({"timestamp":body.timestamp,"connected":body.connected,"fresh":body.fresh,"values":body.values})
    );
    Ok(())
}
