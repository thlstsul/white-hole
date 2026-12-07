use cached::proc_macro::once;
use publicsuffix::List;
use reqwest::get;
use sqlx::{Error, SqlitePool, sqlite::SqliteQueryResult};

use crate::error::{GetPublicSuffixError, SyncPublicSuffixError};

/// 编译期内嵌的 PSL 数据（release 构建时由 build.rs 更新），
/// 用于首次启动或离线时兜底，避免表为空
const SEED: &str = include_str!("../assets/public_suffix_list.dat");

#[once(ttl_secs = 90000, sync_writes = true)]
pub async fn get_public_suffix_cached(pool: &SqlitePool) -> Result<List, GetPublicSuffixError> {
    let content = get_public_suffix(pool, false).await?;
    Ok(content.parse()?)
}

pub async fn sync_public_suffix(pool: &SqlitePool) -> Result<(), SyncPublicSuffixError> {
    if get_public_suffix(pool, true).await.is_ok() {
        return Ok(());
    }

    // 空占位种子（构建时下载失败的占位文件）不落库，避免空内容
    // 短路后续播种逻辑并占用当日刷新窗口
    if get_public_suffix(pool, false).await.is_err() && !SEED.trim().is_empty() {
        update_public_suffix(pool, SEED).await?;
    }

    let content: String = match get("https://publicsuffix.org/list/public_suffix_list.dat").await {
        Ok(resp) => match resp.text().await {
            Ok(content) => content,
            Err(e) => {
                log::error!("刷新 public suffix 失败：{e}");
                return Ok(());
            }
        },
        Err(e) => {
            log::error!("刷新 public suffix 失败：{e}");
            return Ok(());
        }
    };

    update_public_suffix(pool, &content).await?;

    Ok(())
}

pub async fn get_public_suffix(pool: &SqlitePool, must_today: bool) -> Result<String, Error> {
    if must_today {
        sqlx::query_scalar!(
            "select content from public_suffix_list where create_time > date('now', 'localtime') limit 1"
        )
        .fetch_one(pool)
        .await
    } else {
        sqlx::query_scalar!("select content from public_suffix_list limit 1")
            .fetch_one(pool)
            .await
    }
}

pub async fn update_public_suffix(
    pool: &SqlitePool,
    content: &str,
) -> Result<SqliteQueryResult, Error> {
    sqlx::query!("delete from public_suffix_list;insert into public_suffix_list(content, create_time) values (?, datetime('now', 'localtime'))", content).execute(pool).await
}
