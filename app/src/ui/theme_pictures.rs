//! The sample pictures of the More themes panel. Written by `make_theme_pictures`
//! (theme_pictures_make.rs); don't edit by hand.

const PICTURES: &[(&str, &[u8])] = &[
    ("classic-week", include_bytes!("../../assets/themes/classic-week.jpg")),
    ("classic-now", include_bytes!("../../assets/themes/classic-now.jpg")),
    ("classic-tonight", include_bytes!("../../assets/themes/classic-tonight.jpg")),
    ("modern-week", include_bytes!("../../assets/themes/modern-week.jpg")),
    ("modern-now", include_bytes!("../../assets/themes/modern-now.jpg")),
    ("modern-tonight", include_bytes!("../../assets/themes/modern-tonight.jpg")),
    ("light-week", include_bytes!("../../assets/themes/light-week.jpg")),
    ("light-now", include_bytes!("../../assets/themes/light-now.jpg")),
    ("light-tonight", include_bytes!("../../assets/themes/light-tonight.jpg")),
    ("high_contrast-week", include_bytes!("../../assets/themes/high_contrast-week.jpg")),
    ("high_contrast-now", include_bytes!("../../assets/themes/high_contrast-now.jpg")),
    ("high_contrast-tonight", include_bytes!("../../assets/themes/high_contrast-tonight.jpg")),
    ("winter-week", include_bytes!("../../assets/themes/winter-week.jpg")),
    ("winter-now", include_bytes!("../../assets/themes/winter-now.jpg")),
    ("winter-tonight", include_bytes!("../../assets/themes/winter-tonight.jpg")),
    ("severe-week", include_bytes!("../../assets/themes/severe-week.jpg")),
    ("severe-now", include_bytes!("../../assets/themes/severe-now.jpg")),
    ("severe-tonight", include_bytes!("../../assets/themes/severe-tonight.jpg")),
    ("minimal-week", include_bytes!("../../assets/themes/minimal-week.jpg")),
    ("minimal-now", include_bytes!("../../assets/themes/minimal-now.jpg")),
    ("minimal-tonight", include_bytes!("../../assets/themes/minimal-tonight.jpg")),
    ("glass-week", include_bytes!("../../assets/themes/glass-week.jpg")),
    ("glass-now", include_bytes!("../../assets/themes/glass-now.jpg")),
    ("glass-tonight", include_bytes!("../../assets/themes/glass-tonight.jpg")),
    ("spring-week", include_bytes!("../../assets/themes/spring-week.jpg")),
    ("spring-now", include_bytes!("../../assets/themes/spring-now.jpg")),
    ("spring-tonight", include_bytes!("../../assets/themes/spring-tonight.jpg")),
    ("summer-week", include_bytes!("../../assets/themes/summer-week.jpg")),
    ("summer-now", include_bytes!("../../assets/themes/summer-now.jpg")),
    ("summer-tonight", include_bytes!("../../assets/themes/summer-tonight.jpg")),
    ("fall-week", include_bytes!("../../assets/themes/fall-week.jpg")),
    ("fall-now", include_bytes!("../../assets/themes/fall-now.jpg")),
    ("fall-tonight", include_bytes!("../../assets/themes/fall-tonight.jpg")),
    ("tropical-week", include_bytes!("../../assets/themes/tropical-week.jpg")),
    ("tropical-now", include_bytes!("../../assets/themes/tropical-now.jpg")),
    ("tropical-tonight", include_bytes!("../../assets/themes/tropical-tonight.jpg")),
];

pub fn get(key: &str) -> Option<&'static [u8]> {
    PICTURES.iter().find(|(k, _)| *k == key).map(|(_, bytes)| *bytes)
}
