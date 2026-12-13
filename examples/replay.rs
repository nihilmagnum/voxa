use std::{env, fs, time::Instant};
use voxa::{Action, Dictation, Dictionary, Failure, Shortcut, Whisper, process_recording, revise};

fn main() {
    voxa::initialize_process();
    let mut recognizer =
        Whisper::load(env::var("VOXA_MODEL").unwrap(), env::current_exe().unwrap()).unwrap();
    let mut voxa = Dictation::default();
    let dictionary = Dictionary::from_lines(&env::var("VOXA_TERMS").unwrap_or_default());
    for file in env::args().skip(1) {
        voxa.press(Shortcut::Hold);
        let audio = fs::read(&file).unwrap();
        let start = Instant::now();
        assert!(matches!(voxa.release(Shortcut::Hold), Action::Finish));
        let output = process_recording(
            &dictionary,
            |terms| {
                let text = recognizer
                    .recognize(audio, terms)
                    .map_err(|_| Failure::Recognition)?;
                println!("{file}\tASR\t{:.2}\t{text}", start.elapsed().as_secs_f32());
                Ok(text)
            },
            revise,
        )
        .unwrap();
        let result = voxa.display(output).unwrap();
        println!(
            "{file}\t{:.2}\t{}\t{}",
            start.elapsed().as_secs_f32(),
            result.may_insert(),
            result.text()
        );
    }
}
