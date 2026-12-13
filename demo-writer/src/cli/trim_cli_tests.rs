use super::*;

#[test]
fn round_list_is_sorted_and_deduplicated() {
    assert_eq!(parse_round_list("7, 3,7").unwrap(), vec![3, 7]);
}

#[test]
fn round_list_rejects_non_positive_values() {
    assert!(parse_round_list("1,0,2").is_err());
}

#[test]
fn trim_cli_accepts_upgrade_and_requires_upgrade_for_overrides() {
    let cli = Cli::try_parse_from([
        "demo-writer",
        "trim",
        "in.dem",
        "--round",
        "1",
        "--upgrade",
        "-o",
        "out.dem",
    ])
    .expect("trim --upgrade should parse");
    match cli.command {
        Command::Trim(args) => assert!(args.upgrade),
        _ => panic!("expected Command::Trim"),
    }

    let err = Cli::try_parse_from([
        "demo-writer",
        "trim",
        "in.dem",
        "--round",
        "1",
        "--target-reference",
        "ref.dem",
        "-o",
        "out.dem",
    ]);
    assert!(
        err.is_err(),
        "--target-reference without --upgrade must be rejected"
    );
}
