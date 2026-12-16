use super::{FILLERS, Token, preserves_words, russian_word};

pub(super) fn accepts(source: Vec<Token>, result: &[Token]) -> bool {
    if result.len() >= source.len() {
        return false;
    }
    let words = without_fillers(source);
    preserves_words(&words, result) || rephrased(&words, result)
}

fn without_fillers(words: Vec<Token>) -> Vec<Token> {
    let mut kept = Vec::with_capacity(words.len());
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let key = word.key.as_str();
        let beginning = kept.is_empty();
        let detached = beginning || word.pause_before;
        match (key, words.as_slice()) {
            ("ну", [next, _, ..])
                if beginning && matches!(next.key.as_str(), "короче" | "типа") =>
            {
                words.next();
            }
            _ if FILLERS.contains(&key) => continue,
            ("короче" | "типа" | "значит" | "like", [next, ..])
                if detached && next.pause_before =>
            {
                continue;
            }
            ("слушай" | "well" | "so", [next, ..]) if beginning && next.pause_before => {
                continue;
            }
            ("в", [next, after, ..]) if next.key == "общем" && detached && after.pause_before =>
            {
                words.next();
            }
            ("как", [next, after, ..])
                if next.key == "бы"
                    && !beginning
                    && !after.protected()
                    && (!word.pause_before || after.pause_before) =>
            {
                words.next();
            }
            _ => kept.push(word),
        }
    }
    kept
}

fn strip_opening<'a>(words: &'a [Token<'a>], openings: &[&str]) -> Option<&'a [Token<'a>]> {
    openings.iter().find_map(|phrase| {
        let mut rest = words.iter();
        phrase
            .split_ascii_whitespace()
            .all(|key| rest.next().is_some_and(|word| word.key == key))
            .then_some(rest.as_slice())
    })
}

fn rephrased(source: &[Token], result: &[Token]) -> bool {
    if let Some(wish) = strip_opening(source, &["я хотел", "я хотела"])
        && let Some(question) =
            strip_opening(wish, &["бы узнать", "бы спросить", "узнать", "спросить"])
    {
        return preserves_words(question, result) || direct_question(question, result);
    }
    if let Some([you, modal, body @ ..]) =
        strip_opening(source, &["i just wanted to ask if", "i wanted to ask if"])
        && let [question, who, short @ ..] = result
    {
        return you.key == "you"
            && who.key == you.key
            && matches!(modal.key.as_str(), "could" | "can" | "would")
            && modal.key == question.key
            && preserves_words(body, short);
    }
    if let Some(body) = strip_opening(source, &["я думаю что", "я думаю"])
        && let Some(short) = strip_opening(result, &["думаю"])
    {
        return preserves_words(body, short) || object_first(body, short);
    }
    if let [verb, name, that, body @ ..] = source
        && let [action, who, short @ ..] = result
        && matches!(verb.key.as_str(), "скажи" | "напиши" | "передай")
        && verb.key == action.key
        && name.key == who.key
        && that.key == "что"
    {
        return preserves_words(body, short);
    }
    if let Some([past, body @ ..]) = strip_opening(
        source,
        &[
            "мне бы хотелось чтобы ты",
            "я хотел бы чтобы ты",
            "я хотела бы чтобы ты",
        ],
    ) && let Some([verb, short @ ..]) = strip_opening(result, &["можешь"])
        && let Some(stem) = verb.key.strip_suffix("ть")
    {
        return russian_word(stem)
            && past
                .key
                .strip_suffix('л')
                .or_else(|| past.key.strip_suffix("ла"))
                == Some(stem)
            && preserves_words(body, short);
    }
    direct_question(source, result) || object_first(source, result)
}

fn direct_question(source: &[Token], result: &[Token]) -> bool {
    let [modal, li, who, body @ ..] = source else {
        return false;
    };
    let [question, short @ ..] = result else {
        return false;
    };
    matches!(
        (modal.key.as_str(), who.key.as_str()),
        ("можешь", "ты") | ("можете", "вы")
    ) && li.key == "ли"
        && modal.key == question.key
        && preserves_words(body, short)
}

fn object_first(source: &[Token], result: &[Token]) -> bool {
    let [modal, verb, object, body @ ..] = source else {
        return false;
    };
    let [what, should, action, short @ ..] = result else {
        return false;
    };
    matches!(modal.key.as_str(), "надо" | "нужно")
        && should.key == "стоит"
        && (verb.key.ends_with("ть") || verb.key.ends_with("ти"))
        && verb.key == action.key
        && !object.protected()
        && russian_word(&object.key)
        && object.key == what.key
        && preserves_words(body, short)
}
