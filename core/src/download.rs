use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use futures_util::{stream, StreamExt};
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub dest: PathBuf,
    pub sha1: Option<String>,
}

async fn is_valid(path: &Path, sha1: Option<&str>) -> bool {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return false;
    };
    match sha1 {
        Some(expected) => hex::encode(Sha1::digest(&bytes)).eq_ignore_ascii_case(expected),
        None => true,
    }
}

/// Skips the download if the file already exists and matches the SHA1.
pub async fn download_verified(client: &reqwest::Client, task: &DownloadTask) -> Result<()> {
    if is_valid(&task.dest, task.sha1.as_deref()).await {
        return Ok(());
    }
    if let Some(parent) = task.dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let mut tmp_name = task.dest.as_os_str().to_owned();
    tmp_name.push(".part");
    let tmp = PathBuf::from(tmp_name);

    let mut resp = client.get(&task.url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut hasher = Sha1::new();
    while let Some(chunk) = resp.chunk().await? {
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);

    if let Some(expected) = &task.sha1 {
        let got = hex::encode(hasher.finalize());
        if !got.eq_ignore_ascii_case(expected) {
            let _ = tokio::fs::remove_file(&tmp).await;
            bail!("SHA1 mismatch for {}: expected {expected}, got {got}", task.url);
        }
    }
    tokio::fs::rename(&tmp, &task.dest).await?;
    Ok(())
}

/// Downloads all tasks in parallel. `on_progress(done, total)` runs after each finished file.
pub async fn download_all(
    client: &reqwest::Client,
    tasks: Vec<DownloadTask>,
    concurrency: usize,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<()> {
    let total = tasks.len();
    let mut done = 0;
    let mut results = stream::iter(tasks)
        .map(|task| async move {
            download_verified(client, &task)
                .await
                .with_context(|| format!("downloading {}", task.url))
        })
        .buffer_unordered(concurrency);

    while let Some(result) = results.next().await {
        result?;
        done += 1;
        on_progress(done, total);
    }
    Ok(())
}
