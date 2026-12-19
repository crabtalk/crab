//! What each service's tools used, per day: counted in memory and written in
//! batches to `service_meters` on the host the service runs on, beside the
//! bytes the service stored, sampled under the empty tool.

use crate::{
    host,
    record::{
        flight::{Flight, Table, Taken, Unflushed},
        usage,
    },
    state::store::Store,
};
use anyhow::Result;
use berm::{Meter, Now, database::Databases};
use berm_api::host::{DatabaseUsage, Metered, Served, ServedDay};
use parking_lot::Mutex;
use rusqlite::{Transaction, params};
use std::{
    collections::{BTreeMap, HashMap, hash_map::Entry},
    fs, mem,
};
use tokio::task;

/// What one service's tool used on one day.
#[derive(Clone)]
pub(crate) struct Day {
    pub service: String,
    pub tool: String,
    pub day: i32,
    pub used: Meter,
}

/// What one service used since its first deploy, and on one day.
#[derive(Default)]
pub(crate) struct Totals {
    pub all: Meter,
    pub on: Meter,
}

/// Meters not yet written, by service, tool and day.
pub(crate) struct Meters {
    pending: Mutex<HashMap<(String, String, i32), Meter>>,
    flight: Mutex<Flight<Day>>,
    now: Now,
}

impl Meters {
    /// Counting after `flushed`, the last generation written.
    pub(crate) fn new(now: Now, flushed: u64) -> Self {
        Self {
            pending: Mutex::default(),
            flight: Mutex::new(Flight::new(Table::Meters, flushed)),
            now,
        }
    }

    /// Count `used` against `service`'s `tool` today.
    pub(crate) fn record(&self, service: &str, tool: &str, used: Meter) {
        let day = (usage::seconds(&self.now) / 86_400) as i32;
        *self
            .pending
            .lock()
            .entry((service.to_owned(), tool.to_owned(), day))
            .or_default() += used;
    }

    /// What each service's tools used on `since` and the days after that is
    /// not yet written.
    pub(crate) fn days(&self, since: i32) -> Unflushed<Day> {
        self.days_in(since, |_| true)
    }

    /// [`Meters::days`] of the services in `scope`, or only `name` when given.
    pub(crate) fn days_of(&self, scope: &str, name: Option<&str>, since: i32) -> Unflushed<Day> {
        self.days_in(since, |service| {
            let (of, named) = host::split(service);
            of == scope && name.is_none_or(|name| name == named)
        })
    }

    fn days_in(&self, since: i32, of: impl Fn(&str) -> bool) -> Unflushed<Day> {
        let pending = self.pending.lock();
        let days = pending
            .iter()
            .filter(|((service, _, day), _)| *day >= since && of(service))
            .map(|((service, tool, day), used)| Day {
                service: service.clone(),
                tool: tool.clone(),
                day: *day,
                used: *used,
            })
            .collect();
        self.flight
            .lock()
            .unflushed(|taken| taken.day >= since && of(&taken.service), days)
    }

    /// Take what is pending, held in flight until [`Meters::land`].
    pub(crate) fn take(&self) -> Taken<Day> {
        let mut pending = self.pending.lock();
        let days = mem::take(&mut *pending)
            .into_iter()
            .map(|((service, tool, day), used)| Day {
                service,
                tool,
                day,
                used,
            })
            .collect();
        self.flight.lock().take(days)
    }

    /// Drop what generation `generation` took once `written`; otherwise
    /// hold it for the next take.
    pub(crate) fn land(&self, generation: u64, written: bool) {
        let _pending = self.pending.lock();
        self.flight.lock().land(generation, written);
    }
}

/// Add `metered` to what is recorded, by day and to `service_totals`, in
/// `tx`. A service no longer deployed is dropped.
pub(crate) fn write(tx: &Transaction<'_>, metered: &Taken<Day>) -> rusqlite::Result<()> {
    metered.write(tx, |tx, metered| {
        metered.iter().try_for_each(
            |Day {
                 service,
                 tool,
                 day,
                 used: meter,
             }| {
                let (scope, name) = host::split(service);
                let inserted = tx
                    .prepare_cached(
                        "INSERT INTO service_meters
                        (scope, name, day, calls, cpu, memory, read, written,
                         proxied, logged, failed, sent, runs, held, tool, sql_cpu)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16
                  WHERE EXISTS (SELECT 1 FROM services WHERE scope = ?1 AND name = ?2)
                 ON CONFLICT (scope, name, tool, day) DO UPDATE SET
                    calls = calls + excluded.calls,
                    cpu = cpu + excluded.cpu,
                    memory = MAX(memory, excluded.memory),
                    read = read + excluded.read,
                    written = written + excluded.written,
                    proxied = proxied + excluded.proxied,
                    logged = logged + excluded.logged,
                    failed = failed + excluded.failed,
                    sent = sent + excluded.sent,
                    runs = runs + excluded.runs,
                    held = held + excluded.held,
                    sql_cpu = sql_cpu + excluded.sql_cpu",
                    )?
                    .execute(params![
                        scope,
                        name,
                        day,
                        meter.calls as i64,
                        meter.cpu as i64,
                        meter.memory as i64,
                        meter.read as i64,
                        meter.written as i64,
                        meter.proxied as i64,
                        meter.logged as i64,
                        meter.failed as i64,
                        meter.sent as i64,
                        meter.runs as i64,
                        meter.held as i64,
                        tool,
                        meter.sql_cpu as i64
                    ])?;
                if inserted == 0 {
                    return Ok(());
                }
                tx.prepare_cached(
                    "INSERT INTO service_totals
                        (scope, name, runs, cpu, read, written, proxied, logged)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT (scope, name) DO UPDATE SET
                        runs = runs + excluded.runs,
                        cpu = cpu + excluded.cpu,
                        read = read + excluded.read,
                        written = written + excluded.written,
                        proxied = proxied + excluded.proxied,
                        logged = logged + excluded.logged",
                )?
                .execute(params![
                    scope,
                    name,
                    meter.runs as i64,
                    meter.cpu as i64,
                    meter.read as i64,
                    meter.written as i64,
                    meter.proxied as i64,
                    meter.logged as i64
                ])?;
                Ok(())
            },
        )
    })
}

/// Record what `service` stores on `day`, as [`stored`] measures it.
pub(crate) async fn sample(
    store: &Store,
    service: &str,
    databases: &Databases,
    code: u64,
    database: Option<DatabaseUsage>,
    day: i32,
) -> Result<()> {
    let kept = stored(store, service, databases, code).await?;
    let (scope, name) = host::split(service);
    let (scope, name) = (scope.to_owned(), name.to_owned());
    let database = database
        .map(|sample| serde_json::to_string(&sample))
        .transpose()?;
    store
        .run(move |conn| {
            conn.execute(
                "INSERT INTO service_meters (scope, name, tool, day, stored, logs, database_usage)
                 SELECT ?1, ?2, '', ?3, ?4, ?5, ?6
                  WHERE EXISTS (SELECT 1 FROM services WHERE scope = ?1 AND name = ?2)
                 ON CONFLICT (scope, name, tool, day) DO UPDATE SET stored = excluded.stored, logs = excluded.logs, database_usage = excluded.database_usage",
                params![scope, name, day, kept.stored as i64, kept.logs as i64, database],
            )?;
            Ok(())
        })
        .await
}

/// The bytes `service` keeps now.
pub(crate) struct Kept {
    /// Its database file and its write-ahead log, if any, its state, the logs
    /// and tapes kept, and its image and compiled code.
    pub stored: u64,
    /// Of `stored`, its logs kept.
    pub logs: u64,
}

/// What `service` keeps now, its database files in `databases` and `code`
/// bytes of image and compiled code.
pub(crate) async fn stored(
    store: &Store,
    service: &str,
    databases: &Databases,
    code: u64,
) -> Result<Kept> {
    let files = [databases.path(service), databases.wal(service)];
    let file: u64 = task::spawn_blocking(move || {
        files
            .iter()
            .filter_map(|file| fs::metadata(file).ok())
            .map(|metadata| metadata.len())
            .sum()
    })
    .await?;
    let (scope, name) = host::split(service);
    let (scope, name) = (scope.to_owned(), name.to_owned());
    let (state, logs): (i64, i64) = store
        .read(move |conn| {
            conn.query_row(
                "SELECT (SELECT COALESCE(SUM(LENGTH(key) + LENGTH(value)), 0) FROM service_state
                          WHERE scope = ?1 AND name = ?2)
                      + COALESCE((SELECT tape_bytes FROM services WHERE scope = ?1 AND name = ?2), 0),
                        COALESCE((SELECT log_bytes FROM services WHERE scope = ?1 AND name = ?2), 0)",
                params![scope, name],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await?;
    Ok(Kept {
        stored: file + state as u64 + logs as u64 + code,
        logs: logs as u64,
    })
}

/// `scope/name`'s meters over the [`usage::WINDOW`] days to `today`, as
/// written and in `unsaved`, by day and tool, oldest first.
pub(crate) async fn read(
    store: &Store,
    scope: &str,
    name: &str,
    today: i32,
    unsaved: Unflushed<Day>,
) -> Result<Vec<Metered>> {
    let (scope, name) = (scope.to_owned(), name.to_owned());
    let since = today - usage::WINDOW;
    store
        .read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT day, calls, cpu, memory, read, written, proxied, stored,
                        logged, failed, sent, runs, held, tool, sql_cpu, database_usage, logs
                   FROM service_meters
                  WHERE scope = ?1 AND name = ?2 AND day > ?3",
            )?;
            let rows = statement.query_map(params![scope, name, since], |row| {
                Ok(Metered {
                    database: row
                        .get::<_, Option<String>>(15)?
                        .map(|value| {
                            serde_json::from_str(&value).map_err(|e| {
                                rusqlite::Error::FromSqlConversionFailure(
                                    15,
                                    rusqlite::types::Type::Text,
                                    e.into(),
                                )
                            })
                        })
                        .transpose()?,
                    day: row.get(0)?,
                    tool: row.get(13)?,
                    calls: row.get::<_, i64>(1)? as u64,
                    cpu: row.get::<_, i64>(2)? as u64,
                    memory: row.get::<_, i64>(3)? as u64,
                    read: row.get::<_, i64>(4)? as u64,
                    written: row.get::<_, i64>(5)? as u64,
                    proxied: row.get::<_, i64>(6)? as u64,
                    stored: row.get::<_, i64>(7)? as u64,
                    logged: row.get::<_, i64>(8)? as u64,
                    failed: row.get::<_, i64>(9)? as u64,
                    sent: row.get::<_, i64>(10)? as u64,
                    runs: row.get::<_, i64>(11)? as u64,
                    held: row.get::<_, i64>(12)? as u64,
                    sql_cpu: row.get::<_, i64>(14)? as u64,
                    logs: row.get::<_, i64>(16)? as u64,
                })
            })?;
            let mut metered = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            let mut at: HashMap<(i32, String), usize> = metered
                .iter()
                .enumerate()
                .map(|(index, row)| ((row.day, row.tool.clone()), index))
                .collect();
            for Day {
                tool, day, used, ..
            } in unsaved
                .resolve(conn)?
                .into_iter()
                .filter(|unsaved| unsaved.day > since)
            {
                match at.entry((day, tool)) {
                    Entry::Occupied(index) => metered[*index.get()] += used,
                    Entry::Vacant(index) => {
                        let tool = index.key().1.clone();
                        index.insert(metered.len());
                        metered.push(fresh(day, tool, used));
                    }
                }
            }
            metered.sort_by(|a, b| (a.day, &a.tool).cmp(&(b.day, &b.tool)));
            Ok(metered)
        })
        .await
}

/// The runs of each service in `scope`, or only `name` when given, as
/// written and in `unsaved`, its meters not yet written, by name: per day over
/// the [`usage::WINDOW`] days to `today`, and in total. A service never run is
/// absent.
pub(crate) async fn served(
    store: &Store,
    scope: &str,
    name: Option<&str>,
    today: i32,
    unsaved: Unflushed<Day>,
) -> Result<BTreeMap<String, Served>> {
    let (scope, name) = (scope.to_owned(), name.map(str::to_owned));
    let since = today - usage::WINDOW;
    store
        .read(move |conn| {
            let (days_sql, totals_sql) = match name {
                Some(_) => (
                    "SELECT name, day, runs, calls, failed FROM service_meters
                      WHERE scope = ?1 AND name = ?2 AND day > ?3",
                    "SELECT name, runs FROM service_totals WHERE scope = ?1 AND name = ?2",
                ),
                None => (
                    "SELECT name, day, runs, calls, failed FROM service_meters
                      WHERE scope = ?1 AND day > ?2",
                    "SELECT name, runs FROM service_totals WHERE scope = ?1",
                ),
            };
            let mut served: BTreeMap<String, (BTreeMap<i32, Meter>, u64)> = BTreeMap::new();
            let mut statement = conn.prepare_cached(totals_sql)?;
            let mut rows = match &name {
                Some(name) => statement.query(params![scope, name])?,
                None => statement.query(params![scope])?,
            };
            while let Some(row) = rows.next()? {
                served.entry(row.get(0)?).or_default().1 += row.get::<_, i64>(1)? as u64;
            }
            let mut statement = conn.prepare_cached(days_sql)?;
            let mut rows = match &name {
                Some(name) => statement.query(params![scope, name, since])?,
                None => statement.query(params![scope, since])?,
            };
            while let Some(row) = rows.next()? {
                let (named, day): (String, i32) = (row.get(0)?, row.get(1)?);
                *served.entry(named).or_default().0.entry(day).or_default() += Meter {
                    runs: row.get::<_, i64>(2)? as u64,
                    calls: row.get::<_, i64>(3)? as u64,
                    failed: row.get::<_, i64>(4)? as u64,
                    ..Meter::default()
                };
            }
            for Day {
                service, day, used, ..
            } in unsaved.resolve(conn)?
            {
                let (days, runs) = served
                    .entry(host::split(&service).1.to_owned())
                    .or_default();
                *runs += used.runs;
                if day > since {
                    *days.entry(day).or_default() += used;
                }
            }
            Ok(served
                .into_iter()
                .map(|(named, (days, runs))| {
                    let days = days
                        .into_iter()
                        .map(|(day, used)| ServedDay {
                            day,
                            runs: used.runs,
                            calls: used.calls,
                            failed: used.failed,
                        })
                        .collect();
                    (named, Served { days, runs })
                })
                .collect())
        })
        .await
}

/// Every service's meters on `since` and the days after, as written and in
/// `unsaved`, by service, day and tool.
pub(crate) async fn since(
    store: &Store,
    since: i32,
    unsaved: Unflushed<Day>,
) -> Result<Vec<(String, Metered)>> {
    store
        .read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT scope, name, day, calls, cpu, memory, read, written, proxied,
                        stored, logged, failed, sent, runs, held, tool, sql_cpu, database_usage, logs
                   FROM service_meters
                  WHERE day >= ?1",
            )?;
            let rows = statement.query_map(params![since], |row| {
                let (scope, name): (String, String) = (row.get(0)?, row.get(1)?);
                Ok((
                    host::join(&scope, &name),
                    Metered {
                        database: row
                            .get::<_, Option<String>>(17)?
                            .map(|value| {
                                serde_json::from_str(&value).map_err(|e| {
                                    rusqlite::Error::FromSqlConversionFailure(
                                        17,
                                        rusqlite::types::Type::Text,
                                        e.into(),
                                    )
                                })
                            })
                            .transpose()?,
                        day: row.get(2)?,
                        tool: row.get(15)?,
                        calls: row.get::<_, i64>(3)? as u64,
                        cpu: row.get::<_, i64>(4)? as u64,
                        memory: row.get::<_, i64>(5)? as u64,
                        read: row.get::<_, i64>(6)? as u64,
                        written: row.get::<_, i64>(7)? as u64,
                        proxied: row.get::<_, i64>(8)? as u64,
                        stored: row.get::<_, i64>(9)? as u64,
                        logged: row.get::<_, i64>(10)? as u64,
                        failed: row.get::<_, i64>(11)? as u64,
                        sent: row.get::<_, i64>(12)? as u64,
                        runs: row.get::<_, i64>(13)? as u64,
                        held: row.get::<_, i64>(14)? as u64,
                        sql_cpu: row.get::<_, i64>(16)? as u64,
                        logs: row.get::<_, i64>(18)? as u64,
                    },
                ))
            })?;
            let mut metered = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            let mut at: HashMap<(String, i32, String), usize> = metered
                .iter()
                .enumerate()
                .map(|(index, (of, row))| ((of.clone(), row.day, row.tool.clone()), index))
                .collect();
            for Day {
                service,
                tool,
                day,
                used,
            } in unsaved.resolve(conn)?
            {
                match at.entry((service, day, tool)) {
                    Entry::Occupied(index) => metered[*index.get()].1 += used,
                    Entry::Vacant(index) => {
                        let (service, _, tool) = index.key().clone();
                        index.insert(metered.len());
                        metered.push((service, fresh(day, tool, used)));
                    }
                }
            }
            Ok(metered)
        })
        .await
}

/// A day's meter of `tool` of only `used`.
fn fresh(day: i32, tool: String, used: Meter) -> Metered {
    let mut row = Metered {
        day,
        tool,
        ..Metered::default()
    };
    row += used;
    row
}

/// What `scope/name` used as written and in `unsaved`, its meters not yet
/// written, since its first deploy and on `day`, counted from the Unix epoch.
pub(crate) async fn used(
    store: &Store,
    scope: &str,
    name: &str,
    day: i32,
    unsaved: Unflushed<Day>,
) -> Result<Totals> {
    let (scope, name) = (scope.to_owned(), name.to_owned());
    store
        .read(move |conn| {
            let mut totals = conn
                .prepare_cached(
                    "SELECT COALESCE(t.cpu, 0), COALESCE(t.read, 0), COALESCE(t.written, 0),
                        COALESCE(t.logged, 0), COALESCE(t.proxied, 0),
                        d.cpu, d.read, d.written, d.logged, d.proxied
                   FROM (SELECT COALESCE(SUM(cpu), 0) AS cpu, COALESCE(SUM(read), 0) AS read,
                                COALESCE(SUM(written), 0) AS written,
                                COALESCE(SUM(logged), 0) AS logged, COALESCE(SUM(proxied), 0) AS proxied
                           FROM service_meters
                          WHERE scope = ?1 AND name = ?2 AND day = ?3) d
                   LEFT JOIN service_totals t ON t.scope = ?1 AND t.name = ?2",
                )?
                .query_row(params![scope, name, day], |row| {
                    let meter = |i: usize| -> rusqlite::Result<Meter> {
                        Ok(Meter {
                            cpu: row.get::<_, i64>(i)? as u64,
                            read: row.get::<_, i64>(i + 1)? as u64,
                            written: row.get::<_, i64>(i + 2)? as u64,
                            logged: row.get::<_, i64>(i + 3)? as u64,
                            proxied: row.get::<_, i64>(i + 4)? as u64,
                            ..Meter::default()
                        })
                    };
                    Ok(Totals {
                        all: meter(0)?,
                        on: meter(5)?,
                    })
                })?;
            for unsaved in unsaved.resolve(conn)? {
                totals.all += unsaved.used;
                if unsaved.day == day {
                    totals.on += unsaved.used;
                }
            }
            Ok(totals)
        })
        .await
}
