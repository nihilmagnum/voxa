use std::{env, fs, time::Instant};
use voxa::{
    application::{DEFAULT_EDITOR, Postprocessing, parse_dictionary, process_recording},
    domain::EditSettings,
    infrastructure::{self, Audio, Whisper, revise},
};

fn main() {
    infrastructure::initialize_process();
    infrastructure::disable_crash_dumps();
    let mut recognizer =
        Whisper::load(env::var("VOXA_MODEL").unwrap(), env::current_exe().unwrap()).unwrap();
    let dictionary = parse_dictionary(&env::var("VOXA_TERMS").unwrap_or_default());
    for file in env::args().skip(1) {
        let audio = fs::read(&file).unwrap();
        let start = Instant::now();
        let result = process_recording(
            &dictionary,
            |terms| {
                let transcript = recognizer.recognize(Audio::from_pcm(audio), terms)?;
                println!(
                    "{file}\tASR\t{:.2}\t{}",
                    start.elapsed().as_secs_f32(),
                    transcript.text
                );
                Ok(transcript)
            },
            &Postprocessing::Enabled {
                editor: DEFAULT_EDITOR.into(),
                editing: EditSettings::default(),
            },
            revise,
        )
        .unwrap();
        println!(
            "{file}\t{:.2}\t{}\t{}",
            start.elapsed().as_secs_f32(),
            result.may_insert(),
            result.text()
        );
    }
}
