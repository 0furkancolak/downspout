//! The commands for Windows, where one program cannot have a window and also write into a terminal. The packages call
//! it `downspout.com`: Windows takes that before `downspout.exe` when somebody types `downspout`.

use downspout::{cli, platform};

fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.is_empty() {
        print!("{}", cli::HELP);
        return Ok(());
    }
    if let Some(code) = cli::run(&arguments, &platform::data_folder()) {
        std::process::exit(code);
    }
    std::process::Command::new(platform::program()?).args(arguments).spawn()?;
    Ok(())
}
