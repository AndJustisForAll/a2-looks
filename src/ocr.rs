//! Text recognition with the PP-OCRv6 models, run through ONNX Runtime.

use std::path::PathBuf;

use anyhow::{Context, Result};
use image::RgbImage;
use rapidocr_core::RapidOcr;
use rapidocr_core::config::{LimitType, PipelineConfig};
use rapidocr_core::model::{DEFAULT_MODEL_SET_NAME, ModelCache, ModelDownloadMode, model_set_by_name};

/// One piece of text and the box around it.
#[derive(Clone, Debug)]
pub struct Text {
    pub text: String,
    pub score: f32,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

pub struct Ocr {
    page: RapidOcr,
    word: RapidOcr,
}

fn model_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("A2LOOK_MODELS") {
        return dir.into();
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("a2look").join("models")
}

impl Ocr {
    /// Loads the models. The first time ever, they're downloaded (about 31 MB) and verified.
    pub fn new() -> Result<Self> {
        let set = model_set_by_name(DEFAULT_MODEL_SET_NAME).context("the OCR models are missing from the list")?;
        let dir = model_dir();
        std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
        let cache = ModelCache::new(dir);
        cache
            .ensure_model_set_for_pipeline(set, PipelineConfig::without_cls(), ModelDownloadMode::Missing)
            .context("couldn't download the text recognition models")?;
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let config = |pipeline| {
            let mut c = cache.config_for(set).with_pipeline(pipeline);
            c.max_side_len = 4000;
            c.inference = c.inference.with_intra_threads((cores / 2).clamp(1, 8));
            if let Some(det) = &mut c.det {
                // Otherwise short wide strips are blown up to 736 px tall first.
                det.limit_type = LimitType::Max;
                det.limit_side_len = 2000;
                // Lone digits score low here. Made-up text is thrown out later, by where it is.
                det.box_thresh = 0.4;
            }
            c
        };
        Ok(Self {
            page: RapidOcr::new(config(PipelineConfig::without_cls()))?,
            word: RapidOcr::new(config(PipelineConfig::recognition_only()))?,
        })
    }

    /// Finds and reads all the text in a picture.
    pub fn read(&mut self, img: &RgbImage) -> Result<Vec<Text>> {
        let out = self.page.run_image(img)?;
        Ok(out
            .lines
            .into_iter()
            .map(|l| {
                let p = l.bbox.points;
                let edge = |i: usize, f: fn(f32, f32) -> f32| p[1..].iter().fold(p[0][i], |a, q| f(a, q[i]));
                Text {
                    text: l.text.trim().to_string(),
                    score: l.score,
                    x0: edge(0, f32::min),
                    y0: edge(1, f32::min),
                    x1: edge(0, f32::max),
                    y1: edge(1, f32::max),
                }
            })
            .collect())
    }

    /// Reads a picture that is known to hold a single piece of text.
    pub fn read_word(&mut self, img: &RgbImage) -> Result<Option<String>> {
        Ok(self.word.run_image(img)?.lines.into_iter().next().map(|l| l.text))
    }
}
