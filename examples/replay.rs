use std::{env, fs, time::Instant};
use voxa::{DictationService, Shortcut, Whisper};

fn main() {
    let mut recognizer = Whisper::load(env::var("VOXA_MODEL").unwrap()).unwrap();
    let mut voxa = DictationService::default();
    for file in env::args().skip(1) {
        voxa.press(Shortcut::Hold);
        let audio = fs::read(&file).unwrap();
        let start = Instant::now();
        let recording = voxa.release(Shortcut::Hold).unwrap();
        let dictionary = ["RabbitMQ".to_string()];
        let text = recognizer.recognize(audio, &dictionary).unwrap();
        let recognized = start.elapsed().as_secs_f32();
        let raw = recording.transcribed(text);
        print!("{file}\t{recognized:.2}\t{}", raw.text());
        let result = raw.edit(voxa::revise).spell(&dictionary);
        let edited = result.may_insert();
        voxa.display(result);
        println!(
            "\t{:.2}\t{edited}\t{}",
            start.elapsed().as_secs_f32(),
            voxa.text().unwrap()
        );
    }
}
