use chrono::Utc;

use crate::config::Settings;
use crate::db::EpisodicDb;
use crate::sensors::vision::AmbientVision;

use super::super::studio_tags::{find_xml_tag_end, parse_tag_attr};

pub fn vision_latest_frame_path(settings: &Settings) -> std::path::PathBuf {
    settings
        .db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("./data"))
        .join("latest_glance.jpg")
}

pub(crate) fn mentions_camera_look(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "camera",
        "webcam",
        "look at me",
        "can you see",
        "what do you see",
        "do you see",
        "take a look",
        "how do i look",
        "holding up",
        "what am i holding",
        "in front of the camera",
        "my room look",
        "see my room",
        "see me",
        "ambient vision",
        "your eyes",
        "take a pic",
        "take a photo",
        "snap a pic",
        "snap a photo",
        "post a photo",
        "camera story",
        "look around",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

fn resolve_sandbox_image_path(settings: &Settings, rel: &str) -> Option<std::path::PathBuf> {
    let clean_rel = rel.trim_start_matches('/');
    if clean_rel.is_empty() {
        return None;
    }
    let eff = settings.effective();
    for sb in &eff.sandboxes {
        let matched_sub = clean_rel
            .strip_prefix(&format!("{}/", sb.dir))
            .or_else(|| clean_rel.strip_prefix(&format!("{}/", sb.id)));
        if let Some(sub) = matched_sub {
            let mut roots = Vec::with_capacity(2);
            if sb.is_contribution_mode() {
                roots.push(crate::core::contrib_worktree::resolve_agent_contrib_dir(
                    sb,
                    &settings.sandbox_dir,
                    &settings.agent_id,
                ));
            }
            roots.push(sb.resolve_dir(&settings.sandbox_dir));
            for root in roots {
                let joined = root.join(sub);
                if let (Ok(b), Ok(f)) =
                    (std::fs::canonicalize(&root), std::fs::canonicalize(&joined))
                {
                    if f.starts_with(&b) && f.is_file() {
                        return Some(f);
                    }
                }
            }
        }
    }
    let joined = settings.sandbox_dir.join(clean_rel);
    let base_canon = std::fs::canonicalize(&settings.sandbox_dir).ok()?;
    let file_canon = std::fs::canonicalize(&joined).ok()?;
    if file_canon.starts_with(&base_canon) && file_canon.is_file() {
        Some(file_canon)
    } else {
        None
    }
}

pub(crate) async fn extract_and_apply_send_image_tags(
    reply: &str,
    settings: &Settings,
    vision: &tokio::sync::Mutex<AmbientVision>,
    db: &EpisodicDb,
) -> String {
    let mut current = reply.to_string();
    let mut emitted_markers: Vec<String> = Vec::new();
    let _ = std::fs::create_dir_all(&settings.gallery_dir);

    for img_idx in 0..4 {
        let Some(start) = current.find("<send_image") else {
            break;
        };
        let after_open = &current[start..];
        let Some(gt_rel) = after_open.find('>') else {
            break;
        };
        let open_tag = after_open[..=gt_rel].to_string();
        let is_self_closing = open_tag.trim_end().ends_with("/>");

        let (inner_body, full_end) = if is_self_closing {
            (String::new(), start + gt_rel + 1)
        } else {
            let body_start = start + gt_rel + 1;
            let Some(close_rel) = current[body_start..].find("</send_image>") else {
                break;
            };
            (
                current[body_start..body_start + close_rel].trim().to_string(),
                body_start + close_rel + "</send_image>".len(),
            )
        };

        let path_attr = parse_tag_attr(&open_tag, "path");
        let url_attr = parse_tag_attr(&open_tag, "url");
        let cam_attr = parse_tag_attr(&open_tag, "camera");
        let caption_attr = parse_tag_attr(&open_tag, "caption");

        current = format!(
            "{}{}",
            current[..start].trim_end(),
            if current[full_end..].trim_start().is_empty() {
                String::new()
            } else {
                format!("\n{}", current[full_end..].trim_start())
            }
        )
        .trim()
        .to_string();

        let stamp = Utc::now().timestamp_millis();
        let idx_suffix = if img_idx == 0 {
            String::new()
        } else {
            format!("-{img_idx}")
        };
        let mut gallery_rel: Option<String> = None;

        // 1. Inline SVG artwork/diagram inside <send_image><svg ...>...</svg></send_image>
        if let Some(svg_start) = inner_body.find("<svg") {
            if let Some(svg_end_rel) = inner_body[svg_start..].rfind("</svg>") {
                let svg_clean = &inner_body[svg_start..svg_start + svg_end_rel + "</svg>".len()];
                if !svg_clean.to_ascii_lowercase().contains("<script") && svg_clean.len() <= 512_000
                {
                    let fname = format!("subcore-art-{stamp}{idx_suffix}.svg");
                    let dest = settings.gallery_dir.join(&fname);
                    if std::fs::write(&dest, svg_clean.as_bytes()).is_ok() {
                        gallery_rel = Some(format!("/gallery/{fname}"));
                    }
                }
            }
        }

        // 2. Live camera snapshot when requested & Ambient Vision + visual frames are enabled
        if gallery_rel.is_none()
            && cam_attr
                .as_deref()
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
                .unwrap_or(false)
            && !settings.mock_hardware
        {
            let frame_path = vision_latest_frame_path(settings);
            let mut vis = vision.lock().await;
            if vis.state.enabled && vis.state.allow_llm_glances {
                let _ = vis.glance_once(db, Some(&frame_path)).await;
                if frame_path.is_file() {
                    let fname = format!("subcore-cam-{stamp}{idx_suffix}.jpg");
                    let dest = settings.gallery_dir.join(&fname);
                    if std::fs::copy(&frame_path, &dest).is_ok() {
                        gallery_rel = Some(format!("/gallery/{fname}"));
                    }
                }
            }
        }

        // 3. Local gallery, sandbox, or latest camera frame path
        if gallery_rel.is_none() {
            if let Some(raw_path) = path_attr.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if let Some(fname) = raw_path.strip_prefix("/gallery/") {
                    if !fname.contains("..")
                        && !fname.contains('/')
                        && settings.gallery_dir.join(fname).is_file()
                    {
                        gallery_rel = Some(format!("/gallery/{fname}"));
                    }
                } else {
                    let candidate_opt: Option<std::path::PathBuf> = if let Some(rel) = raw_path
                        .strip_prefix("/sandbox/")
                        .or_else(|| raw_path.strip_prefix("/workspace/"))
                    {
                        resolve_sandbox_image_path(settings, rel)
                    } else {
                        let latest_cam = vision_latest_frame_path(settings);
                        let p = std::path::PathBuf::from(raw_path);
                        let p_canon = std::fs::canonicalize(&p).ok();
                        let cam_match = std::fs::canonicalize(&latest_cam)
                            .ok()
                            .zip(p_canon.as_ref())
                            .map(|(a, b)| a == *b)
                            .unwrap_or(false);
                        let gal_match = std::fs::canonicalize(&settings.gallery_dir)
                            .ok()
                            .zip(p_canon.as_ref())
                            .map(|(g, f)| f.starts_with(&g) && f.is_file())
                            .unwrap_or(false);
                        let sb_match = p_canon.as_ref().is_some_and(|f| {
                            f.is_file()
                                && settings.effective().sandboxes.iter().any(|sb| {
                                    let base = sb.resolve_dir(&settings.sandbox_dir);
                                    let in_base = std::fs::canonicalize(&base)
                                        .ok()
                                        .is_some_and(|r| f.starts_with(&r));
                                    if in_base || !sb.is_contribution_mode() {
                                        return in_base;
                                    }
                                    let wt = crate::core::contrib_worktree::resolve_agent_contrib_dir(
                                        sb,
                                        &settings.sandbox_dir,
                                        &settings.agent_id,
                                    );
                                    std::fs::canonicalize(&wt)
                                        .ok()
                                        .is_some_and(|r| f.starts_with(&r))
                                })
                        });
                        if cam_match || gal_match || sb_match {
                            p_canon
                        } else {
                            None
                        }
                    };

                    if let Some(src_path) = candidate_opt {
                        let ext = src_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .unwrap_or_default();
                        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg") {
                            if let Ok(meta) = std::fs::metadata(&src_path) {
                                if meta.len() > 0 && meta.len() <= 12 * 1024 * 1024 {
                                    let fname = format!("subcore-{stamp}{idx_suffix}.{ext}");
                                    let dest = settings.gallery_dir.join(&fname);
                                    if std::fs::copy(&src_path, &dest).is_ok() {
                                        gallery_rel = Some(format!("/gallery/{fname}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 4. Remote public image URL (e.g. artwork or visual find)
        if gallery_rel.is_none() {
            if let Some(url) = url_attr.as_deref().map(str::trim).filter(|u| {
                u.starts_with("https://") || u.starts_with("http://")
            }) {
                if let Ok(client) = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_secs(10))
                    .user_agent("Subcore/0.2")
                    .build()
                {
                    if let Ok(resp) = client.get(url).send().await {
                        if resp.status().is_success() {
                            let ctype = resp
                                .headers()
                                .get(reqwest::header::CONTENT_TYPE)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            let ext = if ctype.contains("png") {
                                Some("png")
                            } else if ctype.contains("jpeg") || ctype.contains("jpg") {
                                Some("jpg")
                            } else if ctype.contains("webp") {
                                Some("webp")
                            } else if ctype.contains("gif") {
                                Some("gif")
                            } else if ctype.contains("svg") {
                                Some("svg")
                            } else {
                                None
                            };
                            if let Some(ext) = ext {
                                if let Ok(bytes) = resp.bytes().await {
                                    if !bytes.is_empty() && bytes.len() <= 12 * 1024 * 1024 {
                                        let fname = format!("subcore-web-{stamp}{idx_suffix}.{ext}");
                                        let dest = settings.gallery_dir.join(&fname);
                                        if std::fs::write(&dest, &bytes).is_ok() {
                                            gallery_rel = Some(format!("/gallery/{fname}"));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(rel) = gallery_rel {
            let mut block = format!("[[image:{rel}]]");
            if let Some(cap) = caption_attr.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                block.push('\n');
                block.push_str(cap);
            }
            emitted_markers.push(block);
        }
    }

    if !emitted_markers.is_empty() {
        let joined = emitted_markers.join("\n");
        if current.is_empty() {
            current = joined;
        } else {
            current = format!("{joined}\n\n{current}");
        }
    }
    current
}

fn memegen_encode_segment(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars().take(64) {
        match ch {
            ' ' => out.push('_'),
            '_' => out.push_str("__"),
            '-' => out.push_str("--"),
            '?' => out.push_str("~q"),
            '&' => out.push_str("~a"),
            '%' => out.push_str("~p"),
            '#' => out.push_str("~h"),
            '/' => out.push_str("~s"),
            '"' => out.push_str("''"),
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | ',' | '!' | '\'' | '(' | ')') => {
                out.push(c)
            }
            _ => {}
        }
    }
    if out.is_empty() {
        "_".to_string()
    } else {
        out
    }
}

fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

async fn fetch_reaction_meme_bytes(
    query: &str,
    top: Option<&str>,
    bottom: Option<&str>,
) -> Option<(Vec<u8>, &'static str)> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
        .build()
        .ok()?;
    let q_tokens: Vec<String> = query
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(String::from)
        .collect();

    // 1. Custom captioned photo meme via memegen.link (zero API key)
    if top.is_some() || bottom.is_some() {
        if let Ok(resp) = client.get("https://api.memegen.link/templates/").send().await {
            if let Ok(list) = resp.json::<Vec<serde_json::Value>>().await {
                let mut best_id: Option<String> = None;
                let mut best_score = 0usize;
                for item in &list {
                    let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let hay = format!("{id} {name}");
                    let score = q_tokens
                        .iter()
                        .filter(|t| hay.contains(t.as_str()))
                        .count();
                    if score > best_score && !id.is_empty() {
                        best_score = score;
                        best_id = Some(id.to_string());
                    }
                }
                let tpl = best_id.unwrap_or_else(|| "fine".to_string());
                let t_seg = memegen_encode_segment(top.unwrap_or("_"));
                let b_seg = memegen_encode_segment(bottom.unwrap_or("_"));
                let url = format!("https://api.memegen.link/images/{tpl}/{t_seg}/{b_seg}.png");
                if let Ok(img_resp) = client.get(&url).send().await {
                    if img_resp.status().is_success() {
                        if let Ok(bytes) = img_resp.bytes().await {
                            if bytes.len() >= 512 && bytes.len() <= 8 * 1024 * 1024 {
                                if let Some(ext) = detect_image_ext(&bytes) {
                                    return Some((bytes.to_vec(), ext));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Reaction GIF / photo search via Tenor public search page (zero API key)
    let slug = q_tokens.join("-");
    if !slug.is_empty() {
        let search_url = format!("https://tenor.com/search/{slug}-gifs");
        if let Ok(resp) = client.get(&search_url).send().await {
            if let Ok(html) = resp.text().await {
                let mut urls: Vec<String> = Vec::new();
                let mut rest = html.as_str();
                while let Some(pos) = rest.find("https://media1.tenor.com/m/") {
                    let sub = &rest[pos..];
                    let end = sub
                        .find(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ' ' | '\\'))
                        .unwrap_or(sub.len().min(200));
                    let cand = &sub[..end];
                    if (cand.ends_with(".gif") || cand.ends_with(".webp"))
                        && !urls.iter().any(|u| u == cand)
                    {
                        urls.push(cand.to_string());
                        if urls.len() >= 6 {
                            break;
                        }
                    }
                    rest = &sub[end.max(1)..];
                }
                if !urls.is_empty() {
                    let pick_idx = (Utc::now().timestamp() as usize) % urls.len().min(4);
                    if let Ok(img_resp) = client.get(&urls[pick_idx]).send().await {
                        if img_resp.status().is_success() {
                            if let Ok(bytes) = img_resp.bytes().await {
                                if bytes.len() >= 512 && bytes.len() <= 8 * 1024 * 1024 {
                                    if let Some(ext) = detect_image_ext(&bytes) {
                                        return Some((bytes.to_vec(), ext));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback: classic reaction photo meme from Imgflip public catalog (zero API key)
    if let Ok(resp) = client.get("https://api.imgflip.com/get_memes").send().await {
        if let Ok(val) = resp.json::<serde_json::Value>().await {
            if let Some(memes) = val
                .get("data")
                .and_then(|d| d.get("memes"))
                .and_then(|m| m.as_array())
            {
                let mut best_url: Option<String> = None;
                let mut best_score = 0usize;
                for m in memes {
                    let name = m
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    let url = m.get("url").and_then(|v| v.as_str()).unwrap_or("");
                    let score = q_tokens
                        .iter()
                        .filter(|t| name.contains(t.as_str()))
                        .count();
                    if score > best_score && !url.is_empty() {
                        best_score = score;
                        best_url = Some(url.to_string());
                    }
                }
                if let Some(url) = best_url {
                    if let Ok(img_resp) = client.get(&url).send().await {
                        if img_resp.status().is_success() {
                            if let Ok(bytes) = img_resp.bytes().await {
                                if bytes.len() >= 512 && bytes.len() <= 8 * 1024 * 1024 {
                                    if let Some(ext) = detect_image_ext(&bytes) {
                                        return Some((bytes.to_vec(), ext));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Extract `<meme query="..." />` or `<reaction_meme query="..." top="..." bottom="..." />`,
/// fetch the verified GIF/photo locally into `gallery_dir`, and embed `[[image:/gallery/...]]`.
pub(crate) async fn extract_and_apply_meme_tags(
    reply: &str,
    gallery_dir: &std::path::Path,
) -> String {
    let mut current = reply.to_string();
    let mut seq = 0usize;
    for tag_name in ["<meme", "<reaction_meme"] {
        for _ in 0..2 {
            let Some(start) = current.find(tag_name) else {
                break;
            };
            let next_ch = current[start + tag_name.len()..].chars().next();
            if !matches!(next_ch, Some(' ' | '\t' | '\n' | '>' | '/')) {
                break;
            }
            let Some(tag_end) = find_xml_tag_end(&current, start) else {
                current = current[..start].trim_end().to_string();
                break;
            };
            let header = current[start..tag_end].to_string();
            let close_tag = if tag_name == "<meme" {
                "</meme>"
            } else {
                "</reaction_meme>"
            };
            let (body, after) = if header.trim_end().ends_with("/>") {
                (String::new(), tag_end)
            } else if let Some(rel_close) = current[tag_end..].find(close_tag) {
                (
                    current[tag_end..tag_end + rel_close].trim().to_string(),
                    tag_end + rel_close + close_tag.len(),
                )
            } else {
                (String::new(), tag_end)
            };

            let query = parse_tag_attr(&header, "query")
                .or_else(|| parse_tag_attr(&header, "q"))
                .or_else(|| parse_tag_attr(&header, "template"))
                .filter(|s| !s.is_empty())
                .unwrap_or(body);
            let top = parse_tag_attr(&header, "top");
            let bottom = parse_tag_attr(&header, "bottom");

            let replacement = if !query.trim().is_empty() {
                if let Some((bytes, ext)) =
                    fetch_reaction_meme_bytes(query.trim(), top.as_deref(), bottom.as_deref()).await
                {
                    let _ = std::fs::create_dir_all(gallery_dir);
                    seq += 1;
                    let fname = format!("meme-{}-{seq}.{ext}", Utc::now().timestamp_millis());
                    let dest = gallery_dir.join(&fname);
                    if std::fs::write(&dest, &bytes).is_ok() {
                        format!("\n[[image:/gallery/{fname}]]\n")
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                }
            } else {
                String::new()
            };

            current = format!(
                "{}{}{}",
                current[..start].trim_end(),
                replacement,
                current[after..].trim_start()
            )
            .trim()
            .to_string();
        }
    }
    current
}
