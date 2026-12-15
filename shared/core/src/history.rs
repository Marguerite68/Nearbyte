use crate::model::Transfer;
use anyhow::{Context, Result};
use rusqlite::{params, types::Type, Connection, Error as SqliteError};
use std::path::Path;

pub(crate) struct HistoryStore {
    connection: Connection,
}

impl HistoryStore {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path).context("无法打开传输记录数据库")?;
        connection
            .busy_timeout(std::time::Duration::from_secs(5))
            .context("无法设置传输记录数据库等待时间")?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .context("无法启用传输记录数据库日志")?;
        connection
            .pragma_update(None, "synchronous", "NORMAL")
            .context("无法设置传输记录数据库同步模式")?;
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS transfers (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL,
                    device_name TEXT NOT NULL,
                    direction TEXT NOT NULL,
                    transport TEXT NOT NULL,
                    phase TEXT NOT NULL,
                    bytes INTEGER NOT NULL,
                    total INTEGER NOT NULL,
                    error TEXT,
                    saved_path TEXT,
                    started_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS transfers_started_at
                    ON transfers(started_at);",
            )
            .context("无法初始化传输记录数据库")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
                .context("无法限制传输记录数据库文件权限")?;
        }
        Ok(Self { connection })
    }

    pub(crate) fn load(&self) -> Result<Vec<Transfer>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, name, device_name, direction, transport, phase,
                        bytes, total, error, saved_path, started_at
                 FROM transfers ORDER BY started_at ASC, rowid ASC",
            )
            .context("无法读取传输记录")?;
        let rows = statement.query_map([], |row| {
            let bytes = read_u64(row, 6)?;
            let total = read_u64(row, 7)?;
            let started_at = read_u64(row, 10)?;
            Ok(Transfer {
                id: row.get(0)?,
                name: row.get(1)?,
                device_name: row.get(2)?,
                direction: row.get(3)?,
                transport: row.get(4)?,
                phase: row.get(5)?,
                bytes,
                total,
                error: row.get(8)?,
                saved_path: row.get(9)?,
                started_at,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .context("传输记录数据库内容无效")
    }

    pub(crate) fn mark_interrupted(&mut self) -> Result<()> {
        let transaction = self
            .connection
            .transaction()
            .context("无法开始传输记录更新")?;
        transaction
            .execute(
                "UPDATE transfers
                 SET phase = 'failed', error = '上次运行时传输未完成'
                 WHERE phase NOT IN ('completed', 'failed', 'cancelled')",
                [],
            )
            .context("无法标记未完成的传输")?;
        transaction.commit().context("无法保存传输记录更新")
    }

    pub(crate) fn upsert(&self, task: &Transfer) -> Result<()> {
        self.connection
            .execute(
                "INSERT INTO transfers (
                    id, name, device_name, direction, transport, phase,
                    bytes, total, error, saved_path, started_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    device_name = excluded.device_name,
                    direction = excluded.direction,
                    transport = excluded.transport,
                    phase = excluded.phase,
                    bytes = excluded.bytes,
                    total = excluded.total,
                    error = excluded.error,
                    saved_path = excluded.saved_path",
                params![
                    task.id,
                    task.name,
                    task.device_name,
                    task.direction,
                    task.transport,
                    task.phase,
                    task.bytes as i64,
                    task.total as i64,
                    task.error,
                    task.saved_path,
                    task.started_at as i64,
                ],
            )
            .context("无法保存传输记录")?;
        Ok(())
    }

    pub(crate) fn clear_before(&self, cutoff: Option<u64>) -> Result<usize> {
        let removed = match cutoff {
            Some(cutoff) => self.connection.execute(
                "DELETE FROM transfers
                 WHERE phase IN ('completed', 'failed', 'cancelled') AND started_at >= ?1",
                [cutoff as i64],
            ),
            None => self.connection.execute(
                "DELETE FROM transfers WHERE phase IN ('completed', 'failed', 'cancelled')",
                [],
            ),
        }
        .context("无法清理传输记录")?;
        Ok(removed)
    }
}

fn read_u64(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    u64::try_from(value).map_err(|error| {
        SqliteError::FromSqlConversionFailure(index, Type::Integer, Box::new(error))
    })
}
