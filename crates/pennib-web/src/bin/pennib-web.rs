fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(pennib_web::cli_main(args));
}
