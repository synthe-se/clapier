//! What the rabbit says, in its household's language: the hour, the
//! weather. Written out for a voice to read (numbers the voice reads well
//! stay digits; hours are words, which every voice says the same way).

use super::weather::Sky;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "fr" => Some(Lang::Fr),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
        }
    }
}

const FR_HOURS: [&str; 24] = [
    "minuit",
    "une heure",
    "deux heures",
    "trois heures",
    "quatre heures",
    "cinq heures",
    "six heures",
    "sept heures",
    "huit heures",
    "neuf heures",
    "dix heures",
    "onze heures",
    "midi",
    "treize heures",
    "quatorze heures",
    "quinze heures",
    "seize heures",
    "dix-sept heures",
    "dix-huit heures",
    "dix-neuf heures",
    "vingt heures",
    "vingt et une heures",
    "vingt-deux heures",
    "vingt-trois heures",
];

const EN_NUMBERS: [&str; 12] = [
    "twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven",
];

/// The talking clock's sentence for a full hour (0..=23).
pub fn hour(lang: Lang, h: u8) -> String {
    let h = h % 24;
    match lang {
        Lang::Fr => format!("Il est {}.", FR_HOURS[h as usize]),
        Lang::En => match h {
            0 => "It's midnight.".to_string(),
            12 => "It's noon.".to_string(),
            _ => {
                let part = match h {
                    1..=11 => "in the morning",
                    13..=17 => "in the afternoon",
                    _ => "in the evening",
                };
                format!("It's {} o'clock {part}.", EN_NUMBERS[(h % 12) as usize])
            }
        },
    }
}

/// The weather said aloud: where, how warm, what the sky does.
pub fn weather(lang: Lang, place: &str, celsius: f64, sky: Sky, day: bool) -> String {
    let t = celsius.round() as i64;
    let place = place.trim();
    match lang {
        Lang::Fr => {
            let degrees = match t {
                -1 | 1 => format!("{}1 degré", if t < 0 { "moins " } else { "" }),
                _ if t < 0 => format!("moins {} degrés", -t),
                _ => format!("{t} degrés"),
            };
            let sky = match sky {
                Sky::Sun if day => "le soleil brille",
                Sky::Sun => "le ciel est dégagé",
                Sky::Clouds => "le ciel est couvert",
                Sky::Fog => "il y a du brouillard",
                Sky::Rain => "il pleut",
                Sky::Snow => "il neige",
                Sky::Storm => "il y a de l'orage",
            };
            if place.is_empty() {
                format!("Il fait {degrees}, et {sky}.")
            } else {
                format!("À {place}, il fait {degrees}, et {sky}.")
            }
        }
        Lang::En => {
            let degrees = match t {
                -1 | 1 => format!("{}1 degree", if t < 0 { "minus " } else { "" }),
                _ if t < 0 => format!("minus {} degrees", -t),
                _ => format!("{t} degrees"),
            };
            let sky = match sky {
                Sky::Sun if day => "the sun is shining",
                Sky::Sun => "the sky is clear",
                Sky::Clouds => "the sky is cloudy",
                Sky::Fog => "it's foggy",
                Sky::Rain => "it's raining",
                Sky::Snow => "it's snowing",
                Sky::Storm => "there's a storm",
            };
            if place.is_empty() {
                format!("It's {degrees}, and {sky}.")
            } else {
                format!("In {place}, it's {degrees}, and {sky}.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hour_in_both_languages() {
        assert_eq!(hour(Lang::Fr, 0), "Il est minuit.");
        assert_eq!(hour(Lang::Fr, 1), "Il est une heure.");
        assert_eq!(hour(Lang::Fr, 12), "Il est midi.");
        assert_eq!(hour(Lang::Fr, 18), "Il est dix-huit heures.");
        assert_eq!(hour(Lang::Fr, 21), "Il est vingt et une heures.");
        assert_eq!(hour(Lang::En, 0), "It's midnight.");
        assert_eq!(hour(Lang::En, 7), "It's seven o'clock in the morning.");
        assert_eq!(hour(Lang::En, 12), "It's noon.");
        assert_eq!(hour(Lang::En, 15), "It's three o'clock in the afternoon.");
        assert_eq!(hour(Lang::En, 23), "It's eleven o'clock in the evening.");
        for h in 0..24 {
            assert!(hour(Lang::Fr, h).ends_with('.'));
            assert!(!hour(Lang::En, h).contains("  "));
        }
    }

    #[test]
    fn the_weather_in_words() {
        assert_eq!(
            weather(Lang::Fr, "Rennes", 7.4, Sky::Rain, true),
            "À Rennes, il fait 7 degrés, et il pleut."
        );
        assert_eq!(
            weather(Lang::Fr, "", -0.6, Sky::Snow, true),
            "Il fait moins 1 degré, et il neige."
        );
        assert_eq!(
            weather(Lang::En, "Dublin", -3.2, Sky::Sun, false),
            "In Dublin, it's minus 3 degrees, and the sky is clear."
        );
        assert_eq!(
            weather(Lang::En, "", 1.0, Sky::Storm, true),
            "It's 1 degree, and there's a storm."
        );
    }
}
