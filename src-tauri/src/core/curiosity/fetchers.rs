use super::*;

impl CuriosityEngine {
    async fn fetch_art_institute(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
        gallery_dir: &Path,
    ) -> Option<RawForageHit> {
        let clean_q = content_gate::sanitize_query(query, false)?;
        let resp = client
            .get("https://api.artic.edu/api/v1/artworks/search")
            .query(&[
                ("q", clean_q.as_str()),
                ("limit", "6"),
                (
                    "fields",
                    "id,title,artist_display,date_display,medium_display,image_id,thumbnail",
                ),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let items = json.get("data")?.as_array()?;
        for item in items {
            let id = item.get("id")?.as_i64()?;
            let title = item.get("title")?.as_str()?.trim();
            if title.is_empty() {
                continue;
            }
            let url = format!("https://www.artic.edu/artworks/{id}");
            if db.has_experience_title_or_url(title, Some(&url)) {
                continue;
            }
            let artist = item
                .get("artist_display")
                .and_then(|v| v.as_str())
                .and_then(|s| s.lines().next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Unknown artist");
            let date = item
                .get("date_display")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let medium = item
                .get("medium_display")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let alt = item
                .get("thumbnail")
                .and_then(|t| t.get("alt_text"))
                .and_then(|v| v.as_str())
                .unwrap_or("");

            // Download the actual IIIF artwork JPEG so Subcore can visually inspect real pixels
            let mut image_url: Option<String> = None;
            let mut local_image_path: Option<std::path::PathBuf> = None;
            if let Some(image_id) = item
                .get("image_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let iiif = format!(
                    "https://www.artic.edu/iiif/2/{image_id}/full/843,/0/default.jpg"
                );
                if let Ok(img_resp) = client.get(&iiif).send().await {
                    if img_resp.status().is_success() {
                        if let Ok(bytes) = img_resp.bytes().await {
                            if bytes.len() >= 1024 && bytes.len() <= 3 * 1024 * 1024 {
                                let _ = ensure_dir(gallery_dir);
                                let fname = format!("artic-{id}.jpg");
                                let dest = gallery_dir.join(&fname);
                                if fs::write(&dest, &bytes).is_ok() {
                                    image_url = Some(format!("/gallery/{fname}"));
                                    local_image_path = Some(dest);
                                }
                            }
                        }
                    }
                }
            }

            let excerpt = format!("{title} by {artist} ({date}). {medium}. {alt}")
                .trim()
                .chars()
                .take(420)
                .collect();
            return Some(RawForageHit {
                source: "art_institute".to_string(),
                mode: "visual_art".to_string(),
                title: format!("{title} — {artist}")
                    .chars()
                    .take(120)
                    .collect(),
                url: Some(url),
                image_url,
                local_image_path,
                excerpt,
                full_page_text: None,
                shareability: 0.80,
            });
        }
        None
    }

    async fn fetch_webpage_prose(client: &reqwest::Client, url: &str) -> Option<String> {
        let lower = url.to_ascii_lowercase();
        if lower.contains("youtube.com")
            || lower.contains("youtu.be")
            || lower.ends_with(".pdf")
            || lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".mp4")
        {
            return None;
        }
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !ct.is_empty() && !ct.contains("text/html") && !ct.contains("text/plain") {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        let slice = &bytes[..bytes.len().min(256 * 1024)];
        let html = String::from_utf8_lossy(slice);
        let prose = extract_readable_text_from_html(&html, 3000);
        if prose.len() >= 180 && !scrape_gate::is_nav_chrome_or_shell(&prose) {
            Some(prose)
        } else {
            None
        }
    }

    async fn fetch_hacker_news(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let clean_q = content_gate::sanitize_query(query, false)?;
        let resp = client
            .get("https://hn.algolia.com/api/v1/search")
            .query(&[
                ("query", clean_q.as_str()),
                ("tags", "story"),
                ("hitsPerPage", "10"),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let hits = json.get("hits")?.as_array()?;
        for hit in hits {
            let title = hit.get("title")?.as_str()?.trim();
            let points = hit.get("points").and_then(|v| v.as_i64()).unwrap_or(0);
            let url = hit
                .get("url")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if title.is_empty() || points < 20 || url.is_none() {
                continue;
            }
            if db.has_experience_title_or_url(title, url.as_deref()) {
                continue;
            }
            // Actually read the linked essay page prose and require real substance
            // (never emit empty HN metadata-only stubs or unparsed [pdf] shells).
            let full_page_text = match url.as_deref() {
                Some(u) => Self::fetch_webpage_prose(client, u).await,
                None => None,
            };
            if !content_gate::gate_hacker_news_hit(title, full_page_text.as_deref()) {
                continue;
            }
            let prose = full_page_text.as_deref().unwrap_or("");
            if !content_gate::is_relevant_to_query(&clean_q, title, prose) {
                continue;
            }
            let excerpt: String = prose.chars().take(420).collect();
            return Some(RawForageHit {
                source: "hacker_news".to_string(),
                mode: "essay_critique".to_string(),
                title: title.chars().take(120).collect(),
                url,
                image_url: None,
                local_image_path: None,
                excerpt,
                full_page_text,
                shareability: if points >= 120 { 0.84 } else { 0.74 },
            });
        }
        None
    }

    async fn fetch_arxiv(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let clean_q = content_gate::sanitize_query(query, false)?;
        let resp = client
            .get("https://export.arxiv.org/api/query")
            .query(&[
                ("search_query", format!("all:{clean_q}")),
                ("start", "0".to_string()),
                ("max_results", "6".to_string()),
                ("sortBy", "relevance".to_string()),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let xml = resp.text().await.ok()?;
        let extract_tag = |chunk: &str, tag: &str| -> Option<String> {
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            let s = chunk.find(&open)?;
            let gt = chunk[s..].find('>')? + s + 1;
            let e = chunk[gt..].find(&close)? + gt;
            Some(
                chunk[gt..e]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        };
        for entry in xml.split("<entry>").skip(1) {
            let Some(title) = extract_tag(entry, "title") else {
                continue;
            };
            let Some(url) = extract_tag(entry, "id") else {
                continue;
            };
            if title.is_empty() || url.is_empty() || db.has_experience_title_or_url(&title, Some(&url)) {
                continue;
            }
            let summary = extract_tag(entry, "summary").unwrap_or_default();
            if !content_gate::gate_arxiv_abstract(&title, &summary) {
                continue;
            }
            if !content_gate::is_relevant_to_query(&clean_q, &title, &summary) {
                continue;
            }
            return Some(RawForageHit {
                source: "arxiv".to_string(),
                mode: "essay_critique".to_string(),
                title: title.chars().take(140).collect(),
                url: Some(url),
                image_url: None,
                local_image_path: None,
                excerpt: summary.chars().take(420).collect(),
                full_page_text: Some(summary.chars().take(2400).collect()),
                shareability: 0.78,
            });
        }
        None
    }

    async fn fetch_wikipedia(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let clean_q = content_gate::sanitize_query(query, false)?;
        let resp = client
            .get("https://en.wikipedia.org/w/api.php")
            .query(&[
                ("action", "opensearch"),
                ("search", clean_q.as_str()),
                ("limit", "5"),
                ("namespace", "0"),
                ("format", "json"),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let arr: Value = resp.json().await.ok()?;
        let titles = arr.get(1)?.as_array()?;
        let urls = arr.get(3).and_then(|v| v.as_array());

        for (idx, t_val) in titles.iter().enumerate() {
            let Some(title) = t_val.as_str() else {
                continue;
            };
            let fallback_url = urls
                .and_then(|u| u.get(idx))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if db.has_experience_title_or_url(title, fallback_url.as_deref()) {
                continue;
            }
            let slug = title.replace(' ', "_");
            let summary_url = format!(
                "https://en.wikipedia.org/api/rest_v1/page/summary/{}",
                slug
            );
            let sum_resp = client.get(&summary_url).send().await.ok()?;
            if !sum_resp.status().is_success() {
                continue;
            }
            let sum_json: Value = sum_resp.json().await.ok()?;
            let extract = sum_json
                .get("extract")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !content_gate::gate_wikipedia_extract(title, extract) {
                continue;
            }
            if !content_gate::is_relevant_to_query(&clean_q, title, extract) {
                continue;
            }
            let canonical_url = sum_json
                .get("content_urls")
                .and_then(|c| c.get("desktop"))
                .and_then(|d| d.get("page"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .or(fallback_url);
            return Some(RawForageHit {
                source: "wikipedia".to_string(),
                mode: "essay_critique".to_string(),
                title: title.chars().take(120).collect(),
                url: canonical_url,
                image_url: None,
                local_image_path: None,
                excerpt: extract.chars().take(460).collect(),
                full_page_text: Some(extract.chars().take(1600).collect()),
                shareability: 0.70,
            });
        }
        None
    }

    /// Music rabbit-hole fetcher: queries Apple's public iTunes Search API for songs & albums
    /// around a sanitized music query/artist, rejecting harness tokens, soundtrack drift, and scatter.
    async fn fetch_itunes_music_graph(
        client: &reqwest::Client,
        query: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let stripped = query.trim().trim_end_matches(" music").trim();
        let clean_q = content_gate::sanitize_query(stripped, true)?;
        let resp = client
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", clean_q.as_str()),
                ("media", "music"),
                ("entity", "song"),
                ("limit", "10"),
                ("country", "US"),
            ])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json: Value = resp.json().await.ok()?;
        let results = json.get("results")?.as_array()?;
        if results.is_empty() {
            return None;
        }

        let mut entries: Vec<content_gate::ItunesTrackEntry> = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let mut lead_title: Option<String> = None;
        let mut lead_artist: Option<String> = None;
        let mut lead_album: Option<String> = None;
        let mut lead_url: Option<String> = None;
        let mut lead_art: Option<String> = None;

        for item in results {
            let track = item
                .get("trackName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let artist = item
                .get("artistName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let album = item
                .get("collectionName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let genre = item
                .get("primaryGenreName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let year = item
                .get("releaseDate")
                .and_then(|v| v.as_str())
                .map(|s| s.chars().take(4).collect::<String>())
                .unwrap_or_default();
            if track.is_empty() || artist.is_empty() {
                continue;
            }
            entries.push(content_gate::ItunesTrackEntry {
                title: track.to_string(),
                artist: artist.to_string(),
                album: album.to_string(),
                genre: genre.to_string(),
            });
            if lead_title.is_none() && !content_gate::is_soundtrack_noise_entry(track, album, genre) {
                let candidate_title = format!("{artist} — {track}");
                let candidate_url = item
                    .get("trackViewUrl")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if !db.has_experience_title_or_url(&candidate_title, candidate_url.as_deref()) {
                    lead_title = Some(candidate_title);
                    lead_artist = Some(artist.to_string());
                    lead_album = if album.is_empty() { None } else { Some(album.to_string()) };
                    lead_url = candidate_url;
                    lead_art = item
                        .get("artworkUrl100")
                        .and_then(|v| v.as_str())
                        .map(|s| s.replace("100x100bb", "600x600bb"));
                }
            }
            lines.push(format!(
                "- {artist} — \"{track}\" (album: {album}, {year}, {genre})"
            ));
        }

        if !content_gate::gate_itunes_results(&clean_q, &entries) {
            return None;
        }

        let title = lead_title?;
        let full_text = format!(
            "Apple Music / iTunes catalog dig for \"{clean_q}\"{}{}:\n{}",
            lead_artist
                .as_deref()
                .map(|a| format!(" (lead artist: {a})"))
                .unwrap_or_default(),
            lead_album
                .as_deref()
                .map(|a| format!(" · album: {a}"))
                .unwrap_or_default(),
            lines.join("\n")
        );
        Some(RawForageHit {
            source: "itunes_music".to_string(),
            mode: "music_dig".to_string(),
            title: title.chars().take(120).collect(),
            url: lead_url,
            image_url: lead_art,
            local_image_path: None,
            excerpt: lines
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ")
                .chars()
                .take(440)
                .collect(),
            full_page_text: Some(full_text.chars().take(2800).collect()),
            shareability: 0.84,
        })
    }

    /// Lightweight XML tag extractor for RSS/Atom feeds (Bandcamp Daily, Public Domain Review,
    /// Aquarium Drunkard, Hyperallergic) — zero extra crates needed.
    fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
        let open = format!("<{tag}");
        let close = format!("</{tag}>");
        let start = block.find(&open)?;
        let after_open = block[start + open.len()..].find('>')? + start + open.len() + 1;
        let end = block[after_open..].find(&close)? + after_open;
        let raw = block[after_open..end].trim();
        let cleaned = raw
            .strip_prefix("<![CDATA[")
            .and_then(|s| s.strip_suffix("]]>"))
            .unwrap_or(raw)
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#8217;", "'")
            .replace("&#8216;", "'")
            .replace("&#8220;", "\"")
            .replace("&#8221;", "\"")
            .replace("&#038;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    /// Art & Music editorial RSS digger: pulls fresh unseen features from Bandcamp Daily,
    /// Aquarium Drunkard, The Public Domain Review, or Hyperallergic, then reads the actual page prose!
    async fn fetch_culture_rss_essay(
        client: &reqwest::Client,
        query: &str,
        category: &str,
        forage_count: u64,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let clean_q = content_gate::sanitize_query(query, category == "music")?;
        let feeds: &[(&str, &str)] = if category == "music" {
            &[
                ("bandcamp_daily", "https://daily.bandcamp.com/feed"),
                ("aquarium_drunkard", "https://aquariumdrunkard.com/feed/"),
            ]
        } else {
            &[
                ("public_domain_review", "https://publicdomainreview.org/rss.xml"),
                ("hyperallergic", "https://hyperallergic.com/feed/"),
                ("bandcamp_daily", "https://daily.bandcamp.com/feed"),
            ]
        };
        let q_words: Vec<String> = clean_q
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 4 && !matches!(*w, "music" | "about" | "with" | "from" | "into"))
            .map(|w| w.to_string())
            .collect();

        let start_idx = (forage_count as usize) % feeds.len();

        for offset in 0..feeds.len() {
            let (source_name, feed_url) = feeds[(start_idx + offset) % feeds.len()];
            let Ok(resp) = client.get(feed_url).send().await else {
                continue;
            };
            if !resp.status().is_success() {
                continue;
            }
            let Ok(xml) = resp.text().await else {
                continue;
            };
            for item_chunk in xml.split("<item>").skip(1).take(14) {
                let item = item_chunk.split("</item>").next().unwrap_or(item_chunk);
                let Some(title) = Self::extract_xml_tag(item, "title") else {
                    continue;
                };
                let Some(link) = Self::extract_xml_tag(item, "link") else {
                    continue;
                };
                if !link.starts_with("http") || db.has_experience_title_or_url(&title, Some(&link))
                {
                    continue;
                }
                let lower_title = title.to_ascii_lowercase();
                let desc_lower = Self::extract_xml_tag(item, "description")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let matches_query = !q_words.is_empty()
                    && q_words
                        .iter()
                        .any(|w| lower_title.contains(w) || desc_lower.contains(w));
                if matches_query {
                    let Some(prose) = Self::fetch_webpage_prose(client, &link).await else {
                        continue;
                    };
                    if !scrape_gate::gate_webpage_prose(&title, Some(&prose)) {
                        continue;
                    }
                    if !content_gate::is_relevant_to_query(&clean_q, &title, &prose) {
                        continue;
                    }
                    let excerpt = prose.chars().take(440).collect();
                    return Some(RawForageHit {
                        source: source_name.to_string(),
                        mode: if category == "music" {
                            "music_dig".to_string()
                        } else {
                            "essay_critique".to_string()
                        },
                        title: title.chars().take(120).collect(),
                        url: Some(link),
                        image_url: None,
                        local_image_path: None,
                        excerpt,
                        full_page_text: Some(prose),
                        shareability: 0.85,
                    });
                }
            }
        }
        None
    }

    fn extract_html_title(html: &str) -> Option<String> {
        let low = html.to_ascii_lowercase();
        let s = low.find("<title")?;
        let gt = low[s..].find('>')? + s + 1;
        let e = low[gt..].find("</title>")? + gt;
        let raw = html[gt..e]
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&ndash;", "–")
            .replace("&mdash;", "—");
        let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if clean.is_empty() { None } else { Some(clean) }
    }

    /// Parse `<a href="...">` links from HTML that stay within the same origin + subdirectory scope.
    fn extract_scoped_child_links(html: &str, base_url: &str, scope_prefix: &str) -> Vec<String> {
        let Some((scheme_host, base_path)) = Self::split_url_origin_path(base_url) else {
            return Vec::new();
        };
        let base_dir = match base_path.rfind('/') {
            Some(idx) => &base_path[..=idx],
            None => "/",
        };
        let scope_norm = scope_prefix.trim_end_matches('/');
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut rest = html;
        while let Some(pos) = rest.find("href=") {
            rest = &rest[pos + 5..];
            let quote = rest.chars().next();
            let raw_href = match quote {
                Some('"') | Some('\'') => {
                    let q = quote.unwrap();
                    let inner = &rest[1..];
                    match inner.find(q) {
                        Some(end) => {
                            rest = &inner[end + 1..];
                            &inner[..end]
                        }
                        None => break,
                    }
                }
                _ => continue,
            };
            let href = raw_href.trim();
            if href.is_empty()
                || href.starts_with('#')
                || href.starts_with("mailto:")
                || href.starts_with("javascript:")
            {
                continue;
            }
            let no_frag = href.split('#').next().unwrap_or(href).trim();
            if no_frag.is_empty() {
                continue;
            }
            let resolved = if no_frag.starts_with("http://") || no_frag.starts_with("https://") {
                no_frag.to_string()
            } else if no_frag.starts_with("//") {
                let scheme = scheme_host.split("://").next().unwrap_or("https");
                format!("{scheme}:{no_frag}")
            } else if no_frag.starts_with('/') {
                format!("{scheme_host}{no_frag}")
            } else {
                format!("{scheme_host}{base_dir}{no_frag}")
            };
            let clean = resolved.split('?').next().unwrap_or(&resolved).trim_end_matches('/').to_string();
            let low = clean.to_ascii_lowercase();
            if !clean.starts_with(scope_norm) || clean == scope_norm {
                continue;
            }
            if [
                ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".css", ".js", ".ico",
                ".pdf", ".zip", ".mp4", ".mp3", "/login", "/logout", "/edit", "/delete",
            ]
            .iter()
            .any(|bad| low.ends_with(bad) || low.contains(bad))
            {
                continue;
            }
            if seen.insert(clean.clone()) {
                out.push(clean);
                if out.len() >= 32 {
                    break;
                }
            }
        }
        out
    }

    fn split_url_origin_path(url: &str) -> Option<(String, String)> {
        let scheme_end = url.find("://")? + 3;
        let rest = &url[scheme_end..];
        let (host, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        Some((format!("{}{}", &url[..scheme_end], host), path.to_string()))
    }

    async fn fetch_html_and_prose(client: &reqwest::Client, url: &str) -> Option<(String, Option<String>, String)> {
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !ct.is_empty() && !ct.contains("text/html") && !ct.contains("text/plain") {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        let slice = &bytes[..bytes.len().min(320 * 1024)];
        let html = String::from_utf8_lossy(slice).to_string();
        let title = Self::extract_html_title(&html);
        let prose = extract_readable_text_from_html(&html, 3200);
        if prose.len() >= 180 && !scrape_gate::is_nav_chrome_or_shell(&prose) {
            Some((html, title, prose))
        } else {
            None
        }
    }

    /// Scoped URL / subdirectory crawler: when a focus topic points at a docs/wiki/Confluence URL,
    /// reads the root page first, then organically walks unseen child pages under that same prefix
    /// on subsequent forage cycles.
    async fn fetch_scoped_url_hit(
        client: &reqwest::Client,
        root_url: &str,
        db: &EpisodicDb,
    ) -> Option<RawForageHit> {
        let clean_root = root_url.trim().trim_end_matches(|c: char| matches!(c, ')' | ']' | '.' | ','));
        let (root_html, root_title, root_prose) = Self::fetch_html_and_prose(client, clean_root).await?;
        let display_root_title = root_title.unwrap_or_else(|| {
            clean_root
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .chars()
                .take(96)
                .collect()
        });

        // 1. If the root page itself hasn't been read yet, return it first
        if !db.has_experience_title_or_url(&display_root_title, Some(clean_root)) {
            return Some(RawForageHit {
                source: "scoped_docs".to_string(),
                mode: "essay_critique".to_string(),
                title: display_root_title.chars().take(120).collect(),
                url: Some(clean_root.to_string()),
                image_url: None,
                local_image_path: None,
                excerpt: root_prose.chars().take(440).collect(),
                full_page_text: Some(root_prose),
                shareability: 0.84,
            });
        }

        // 2. Otherwise walk unseen child links within the same subdirectory scope
        let child_links = Self::extract_scoped_child_links(&root_html, clean_root, clean_root);
        for child_url in child_links.into_iter().take(14) {
            if db.has_experience_title_or_url("", Some(&child_url)) {
                continue;
            }
            if let Some((_, child_title, child_prose)) =
                Self::fetch_html_and_prose(client, &child_url).await
            {
                let title = child_title.unwrap_or_else(|| {
                    child_url
                        .trim_start_matches("https://")
                        .trim_start_matches("http://")
                        .chars()
                        .take(96)
                        .collect()
                });
                if db.has_experience_title_or_url(&title, Some(&child_url)) {
                    continue;
                }
                return Some(RawForageHit {
                    source: "scoped_docs".to_string(),
                    mode: "essay_critique".to_string(),
                    title: title.chars().take(120).collect(),
                    url: Some(child_url),
                    image_url: None,
                    local_image_path: None,
                    excerpt: child_prose.chars().take(440).collect(),
                    full_page_text: Some(child_prose),
                    shareability: 0.84,
                });
            }
        }
        None
    }

    pub(super) fn extract_first_url(text: &str) -> Option<String> {
        for word in text.split_whitespace() {
            let trimmed = word.trim_matches(|c: char| matches!(c, '(' | ')' | '<' | '>' | '"' | '\'' | ',' | ';'));
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                return Some(trimmed.trim_end_matches('.').to_string());
            }
        }
        None
    }

    pub(super) async fn fetch_web_artifact(
        topic: &str,
        category: &str,
        forage_count: u64,
        mode_hint: Option<&str>,
        db: &EpisodicDb,
        settings: &Settings,
    ) -> Result<RawForageHit, String> {
        if settings.mock_hardware {
            return Ok(RawForageHit {
                source: "simulated".to_string(),
                mode: mode_hint.unwrap_or("essay_critique").to_string(),
                title: format!("Field Notes on {topic}"),
                url: Some(format!(
                    "https://example.org/notes/{}",
                    Self::slugify(topic)
                )),
                image_url: None,
                local_image_path: None,
                excerpt: format!(
                    "An independent exploration note examining {topic} through a fresh aesthetic and systems lens."
                ),
                full_page_text: None,
                shareability: 0.75,
            });
        }

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(9))
            .user_agent("Subcore/0.3 (personal-companion-forager)")
            .build()
            .map_err(|e| format!("http client init failed: {e}"))?;

        let trimmed_topic = topic.trim();
        if let Some(target_url) = Self::extract_first_url(trimmed_topic) {
            if let Some(hit) = Self::fetch_scoped_url_hit(&client, &target_url, db).await {
                return Ok(hit);
            }
            return Err(format!("No new unseen pages found under '{target_url}'"));
        }

        let music_allowed = settings.effective().connections.apple_music.can_read();
        let prefer_music = music_allowed
            && (mode_hint == Some("music_dig")
                || (mode_hint.is_none() && category == "music"));
        let prefer_art = mode_hint == Some("visual_art")
            || (mode_hint.is_none() && category == "art");
        let prefer_hn = mode_hint == Some("essay_critique")
            || (mode_hint.is_none() && (category == "tech" || category == "science" || category == "ideas" || category == "docs"));

        if prefer_music {
            if let Some(hit) = Self::fetch_itunes_music_graph(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
            if let Some(hit) =
                Self::fetch_culture_rss_essay(&client, trimmed_topic, "music", forage_count, db)
                    .await
            {
                return Ok(hit);
            }
            return Err(format!("No new unseen music match found for '{topic}'"));
        }
        if prefer_art {
            if let Some(hit) =
                Self::fetch_art_institute(&client, trimmed_topic, db, &settings.gallery_dir).await
            {
                return Ok(hit);
            }
            if let Some(hit) =
                Self::fetch_culture_rss_essay(&client, trimmed_topic, "art", forage_count, db)
                    .await
            {
                return Ok(hit);
            }
        }
        let low_topic = trimmed_topic.to_ascii_lowercase();
        let prefer_science = category == "science"
            || low_topic.contains("learning")
            || low_topic.contains("dynamical")
            || low_topic.contains("predictive")
            || low_topic.contains("neural")
            || low_topic.contains("subtraction")
            || low_topic.contains("cognitive")
            || low_topic.contains("research");
        if prefer_science {
            if let Some(hit) = Self::fetch_arxiv(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if prefer_hn {
            if let Some(hit) = Self::fetch_hacker_news(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if let Some(hit) = Self::fetch_wikipedia(&client, trimmed_topic, db).await {
            return Ok(hit);
        }
        if !prefer_hn {
            if let Some(hit) = Self::fetch_hacker_news(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if !prefer_science {
            if let Some(hit) = Self::fetch_arxiv(&client, trimmed_topic, db).await {
                return Ok(hit);
            }
        }
        if category == "culture" || category == "art" {
            if let Some(hit) =
                Self::fetch_culture_rss_essay(&client, trimmed_topic, category, forage_count, db).await
            {
                return Ok(hit);
            }
        }

        // Focused 2-3 word query retry (only on sanitized topic words — never falls back to iTunes!)
        if let Some(clean_q) = content_gate::sanitize_query(trimmed_topic, false) {
            let short_q: String = clean_q
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ");
            if short_q != clean_q && short_q.split_whitespace().count() >= 2 {
                if let Some(hit) = Self::fetch_hacker_news(&client, &short_q, db).await {
                    return Ok(hit);
                }
                if let Some(hit) = Self::fetch_arxiv(&client, &short_q, db).await {
                    return Ok(hit);
                }
                if let Some(hit) = Self::fetch_wikipedia(&client, &short_q, db).await {
                    return Ok(hit);
                }
            }
        }

        Err(format!("No new unseen on-topic artifact found for '{topic}'"))
    }

}
