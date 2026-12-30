use std::collections::BTreeMap;
include!(concat!(env!("OUT_DIR"), "/bundles.rs"));

#[derive(Clone)]
pub struct Translator {
    english: BTreeMap<String, String>,
    active: BTreeMap<String, String>,
}
impl Translator {
    pub fn new(language: &str) -> Self {
        let english = serde_json::from_str(include_str!("../locales/en.json")).unwrap_or_default();
        let detected = if language.is_empty() {
            sys_locale::get_locale().unwrap_or_default()
        } else {
            language.to_owned()
        };
        let code = detected
            .split(['-', '_'])
            .next()
            .unwrap_or("en")
            .to_ascii_lowercase();
        let bundle = BUNDLES
            .iter()
            .find(|(language, _)| *language == code)
            .map(|(_, bundle)| *bundle)
            .unwrap_or(include_str!("../locales/en.json"));
        let active = serde_json::from_str(bundle).unwrap_or_default();
        Self { english, active }
    }
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.active
            .get(key)
            .or_else(|| self.english.get(key))
            .map(String::as_str)
            .unwrap_or(key)
    }
    pub fn with_bundles(
        english: BTreeMap<String, String>,
        active: BTreeMap<String, String>,
    ) -> Self {
        Self { english, active }
    }
    pub fn languages() -> impl Iterator<Item = &'static str> {
        BUNDLES.iter().map(|(code, _)| *code)
    }
    pub fn messages(&self) -> BTreeMap<String, String> {
        let mut messages = self.english.clone();
        messages.extend(self.active.clone());
        messages
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback() {
        let mut en = BTreeMap::new();
        en.insert("missing".into(), "English".into());
        let t = Translator::with_bundles(en, BTreeMap::new());
        assert_eq!(t.t("missing"), "English");
        assert_eq!(Translator::new("pl").t("settings"), "Ustawienia");
        assert_eq!(Translator::new("en").t("settings"), "Settings");
    }
}
