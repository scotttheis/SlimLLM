use super::*;
use clap::Parser as _;

#[derive(Debug, clap::Parser)]
struct Wrap {
    #[command(subcommand)]
    command: HfCommand,
}

fn parse(args: &[&str]) -> Result<HfCommand, clap::Error> {
    let mut all = vec!["hf"];
    all.extend_from_slice(args);
    Wrap::try_parse_from(all).map(|w| w.command)
}

#[test]
fn hf_has_status_connect_and_disconnect() {
    assert!(matches!(parse(&["status"]), Ok(HfCommand::Status)));
    assert!(matches!(parse(&["connect"]), Ok(HfCommand::Connect)));
    assert!(matches!(parse(&["disconnect"]), Ok(HfCommand::Disconnect)));
}

#[test]
fn hf_connect_refuses_a_token_given_as_an_argument() {
    // The token is typed at the prompt only; an argument is an error, never a value.
    assert!(parse(&["connect", "hf_abcdefgh12345678"]).is_err());
}

#[test]
fn hf_disconnect_deletes_the_saved_token_and_is_quiet_when_there_is_none() {
    let tmp = tempfile::tempdir().unwrap();
    hf::save(tmp.path(), "hf_abcdefgh12345678").unwrap();
    assert!(hf::path(tmp.path()).is_file());
    disconnect(tmp.path()).unwrap();
    assert!(!hf::path(tmp.path()).exists());
    // A second disconnect finds nothing and still succeeds.
    disconnect(tmp.path()).unwrap();
}
