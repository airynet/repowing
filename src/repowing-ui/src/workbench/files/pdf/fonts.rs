use hayro::hayro_interpret::{
    InterpreterSettings,
    font::{FontData, FontQuery},
    hayro_cmap::CidFamily,
};
use resvg::usvg::fontdb::{Database, Family, Query, Weight};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

type Faces = HashMap<(CidFamily, Weight), Option<(FontData, u32)>>;

pub(super) struct PageFonts {
    pub settings: InterpreterSettings,
    faces: Arc<Mutex<Faces>>,
}

impl PageFonts {
    pub fn new(database: &'static LazyLock<Arc<Database>>) -> Self {
        let mut settings = InterpreterSettings::default();
        let default = settings.font_resolver;
        // Bound the cache to four collections and two weights per page, even
        // when the PDF refers to a missing font under many different names.
        let faces = Arc::new(Mutex::new(Faces::new()));
        let cache = faces.clone();
        settings.font_resolver = Arc::new(move |query| {
            let FontQuery::Fallback(font) = query else {
                return default(query);
            };
            let Some(collection) = &font.character_collection else {
                return default(query);
            };
            let Some(names) = families(&collection.family) else {
                return default(query);
            };
            let weight = if font.is_bold || font.font_weight >= 600 {
                Weight::BOLD
            } else {
                Weight::NORMAL
            };
            let mut cache = cache.lock().unwrap();
            let face = cache
                .entry((collection.family.clone(), weight))
                .or_insert_with(|| {
                    names.iter().find_map(|name| {
                        let id = database.query(&Query {
                            families: &[Family::Name(name)],
                            weight,
                            ..Default::default()
                        })?;
                        database.with_face_data(id, |bytes, index| {
                            (Arc::new(bytes.to_vec()) as FontData, index)
                        })
                    })
                });
            face.clone().or_else(|| default(query))
        });
        Self { settings, faces }
    }

    pub fn missing(&self) -> bool {
        self.faces.lock().unwrap().values().any(Option::is_none)
    }
}

// Hayro resolves embedded fonts first. For unembedded CID fonts, use only
// known local families for the collection, never a path supplied by the PDF.
fn families(collection: &CidFamily) -> Option<&'static [&'static str]> {
    Some(match collection {
        CidFamily::AdobeGB1 => &[
            "Microsoft YaHei",
            "PingFang SC",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "SimSun",
            "SimHei",
        ],
        CidFamily::AdobeCNS1 => &[
            "Microsoft JhengHei",
            "PingFang TC",
            "Noto Sans CJK TC",
            "Source Han Sans TC",
            "MingLiU",
        ],
        CidFamily::AdobeJapan1 => &[
            "Yu Gothic",
            "Hiragino Sans",
            "Noto Sans CJK JP",
            "Source Han Sans",
            "Meiryo",
            "MS Gothic",
        ],
        CidFamily::AdobeKorea1 => &[
            "Malgun Gothic",
            "Apple SD Gothic Neo",
            "Noto Sans CJK KR",
            "Source Han Sans K",
            "Gulim",
        ],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hayro::hayro_interpret::{
        font::{FallbackFontQuery, StandardFont},
        hayro_cmap::CharacterCollection,
    };
    use resvg::usvg::fontdb::{FaceInfo, ID, Language, Source};

    fn query(family: CidFamily, name: &str, weight: u32) -> FontQuery {
        FontQuery::Fallback(FallbackFontQuery {
            post_script_name: Some(name.into()),
            font_weight: weight,
            character_collection: Some(CharacterCollection {
                family,
                supplement: 0,
            }),
            ..Default::default()
        })
    }

    #[test]
    fn pdf_missing_cjk_warns_only_on_the_affected_page_and_keeps_default_fonts() {
        static EMPTY: LazyLock<Arc<Database>> = LazyLock::new(|| Arc::new(Database::new()));
        let page = PageFonts::new(&EMPTY);
        let resolve = &page.settings.font_resolver;
        assert!(resolve(&FontQuery::Standard(StandardFont::Helvetica)).is_some());
        assert!(resolve(&query(CidFamily::AdobeIdentity, "Latin", 400)).is_some());
        assert!(!page.missing());
        for family in [
            CidFamily::AdobeGB1,
            CidFamily::AdobeCNS1,
            CidFamily::AdobeJapan1,
            CidFamily::AdobeKorea1,
        ] {
            assert!(resolve(&query(family, "Missing", 400)).is_some());
        }
        assert!(page.missing());
        assert_eq!(page.faces.lock().unwrap().len(), 4);
        assert!(!PageFonts::new(&EMPTY).missing());
    }

    #[test]
    fn pdf_cjk_aliases_share_bytes_and_keep_face_index_and_weight() {
        static DB: LazyLock<Arc<Database>> = LazyLock::new(|| {
            let mut db = Database::new();
            for (index, weight) in [(1, Weight::NORMAL), (3, Weight::BOLD)] {
                db.push_face_info(FaceInfo {
                    id: ID::dummy(),
                    source: Source::Binary(Arc::new([1u8, 2, 3])),
                    index,
                    families: vec![("Noto Sans CJK SC".into(), Language::English_UnitedStates)],
                    post_script_name: "Local".into(),
                    style: Default::default(),
                    weight,
                    stretch: Default::default(),
                    monospaced: false,
                });
            }
            Arc::new(db)
        });
        let page = PageFonts::new(&DB);
        let resolve = |name, weight| {
            (page.settings.font_resolver)(&query(CidFamily::AdobeGB1, name, weight)).unwrap()
        };
        let (font, index) = resolve("First", 400);
        assert_eq!(index, 1);
        assert!(Arc::ptr_eq(&font, &resolve("Alias", 400).0));
        assert_eq!(resolve("Heavier", 700).1, 3);
        assert!(!page.missing());
    }
}
