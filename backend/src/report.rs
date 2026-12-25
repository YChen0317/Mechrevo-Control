//! A diagnostic can still be useful offline. A switch test must additionally
//! preserve its result through the optional report prompt and process exit.
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
};

pub fn finish(
    switch_test: bool,
    result: io::Result<()>,
    mut log: String,
    mut input: impl BufRead,
    mut output: impl Write,
    save: impl FnOnce(&str) -> io::Result<PathBuf>,
) -> io::Result<()> {
    if let Err(error) = &result {
        log.push_str(&format!("Service diagnostic: {error}\n"));
    }
    writeln!(output, "{log}\nEnter = exit, S = save report on Desktop")?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if answer.trim().eq_ignore_ascii_case("s") {
        writeln!(output, "{}", save(&log)?.display())?;
    }
    if switch_test { result } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfirmed_switch_is_an_error_after_enter_or_eof() {
        for response in ["\r\n", ""] {
            let mut output = Vec::new();
            let status = finish(
                true,
                Err(io::Error::other("ReadbackMismatch")),
                "Service switch test passed=false\n".into(),
                response.as_bytes(),
                &mut output,
                |_| panic!("did not request a report"),
            );
            assert_eq!(status.unwrap_err().to_string(), "ReadbackMismatch");
            let text = String::from_utf8(output).unwrap();
            assert!(text.contains("ReadbackMismatch") && text.contains("Enter = exit"));
        }
    }

    #[test]
    fn saving_a_report_does_not_mask_a_restore_failure() {
        let mut output = Vec::new();
        let status = finish(
            true,
            Err(io::Error::new(io::ErrorKind::TimedOut, "restore timed out")),
            "RESTORE NOT CONFIRMED\n".into(),
            "S\r\n".as_bytes(),
            &mut output,
            |log| {
                assert!(log.contains("RESTORE NOT CONFIRMED") && log.contains("restore timed out"));
                Ok("saved.txt".into())
            },
        );
        assert_eq!(status.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(String::from_utf8(output).unwrap().contains("saved.txt"));
    }

    #[test]
    fn a_confirmed_switch_and_a_read_only_offline_probe_can_exit_normally() {
        for (test, result) in [(true, Ok(())), (false, Err(io::Error::other("offline")))] {
            let mut output = Vec::new();
            finish(
                test,
                result,
                String::new(),
                "s\n".as_bytes(),
                &mut output,
                |text| {
                    assert_eq!(text.contains("offline"), !test);
                    Ok("saved.txt".into())
                },
            )
            .unwrap();
            assert!(String::from_utf8(output).unwrap().contains("saved.txt"));
        }
    }
}
