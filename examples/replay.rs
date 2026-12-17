use std::{env, fs, time::Instant};
use voxa::{
    application::{
        DEFAULT_EDITOR, ModelService, Postprocessing, SpeechWeights, parse_dictionary,
        process_recording,
    },
    domain::EditSettings,
    infrastructure::{self, Audio, Keyring, LocalModels, Recognizer, revise},
};

fn main() {
    infrastructure::initialize_process();
    infrastructure::disable_crash_dumps();
    let models = ModelService::open(LocalModels, Keyring, env::var("VOXA_MODEL").ok());
    let plan = models.begin_dictation().expect("No speech model installed");
    let executable = env::current_exe().unwrap();
    let executable = match plan.weights {
        SpeechWeights::Whisper(_) => executable,
        SpeechWeights::GigaAm(_) => executable.parent().unwrap().with_file_name("voxa"),
    };
    let mut recognizer = Recognizer::load(plan.weights, executable).unwrap();
    let dictionary = parse_dictionary(&env::var("VOXA_TERMS").unwrap_or_default());
    for file in env::args().skip(1) {
        let audio = fs::read(&file).unwrap();
        let start = Instant::now();
        let result = process_recording(
            &dictionary,
            |terms| {
                let transcript =
                    recognizer.recognize(Audio::from_pcm(audio), terms, plan.recognition)?;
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
