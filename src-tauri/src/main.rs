#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `pulse --connector`: an AI assistant started us to read the briefing. No window.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == pulse_lib::connector::FLAG) {
        std::process::exit(pulse_lib::connector::run(args));
    }
    pulse_lib::run();
}
