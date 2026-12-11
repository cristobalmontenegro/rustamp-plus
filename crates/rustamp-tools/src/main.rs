use anyhow::Result;

fn main() -> Result<()> {
    rustamp_tools::init_tls();
    rustamp_tools::run_cli()
}
