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

/// 无痕内存库播种：从持久库拷贝 public suffix 数据，持久库尚无数据时
/// （首次启动同步任务未跑完）用编译期内嵌种子兜底，避免内存库空表
/// 导致无痕模式下关键词被误判为搜索
pub async fn seed_memory_pool(memory: &SqlitePool, storage: &SqlitePool) -> Result<(), Error> {
    let content = match get_public_suffix(storage, false).await {
        Ok(content) => content,
        // 持久库确无数据（首次启动同步任务未跑完）时用编译期内嵌种子兜底；
        // 其他错误原样传播，避免瞬时 DB 故障被误判为空表
        Err(Error::RowNotFound) if !SEED.trim().is_empty() => SEED.to_string(),
        Err(e) => return Err(e),
    };
    update_public_suffix(memory, &content).await?;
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
