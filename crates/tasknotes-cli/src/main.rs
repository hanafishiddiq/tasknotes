use std::io::Write;

use tasknotes_cli::access::Environment;

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let env = Environment {
        data_dir: std::env::var_os("TASKNOTES_DATA_DIR"),
        agent_key: std::env::var_os(tasknotes_cli::remote::KEY_VARIABLE),
        url: std::env::var_os(tasknotes_cli::remote::URL_VARIABLE),
        keychain: true,
    };
    let outcome = tasknotes_cli::run(&args, &env);
    let mut stdout = std::io::stdout().lock();
    // Nothing useful can be reported if stdout itself is gone.
    let _ = writeln!(stdout, "{}", outcome.body);
    let _ = stdout.flush();
    std::process::exit(outcome.exit_code);
}
