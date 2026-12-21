use std::process::ExitCode;

fn main() -> ExitCode {
    match mamay_fpv::app::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
