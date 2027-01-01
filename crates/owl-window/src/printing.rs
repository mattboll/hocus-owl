//! Printing through the desktop's dialog (gmail-misses.md section 4.3),
//! the `org.freedesktop.portal.Print` portal: `PreparePrint` shows the
//! dialog and answers the paper and a token; the reader makes the PDF on
//! that paper; `Print` hands it over in a sealed memfd with the token, so
//! the dialog is not shown again. Without the portal there is no
//! "Imprimer" (no dialog of ours).

use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "linux")]
use iced::futures::StreamExt;
use owl_reader::Paper;
#[cfg(target_os = "linux")]
use zbus::{OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value};

/// What the dialog answered when the user chose to print.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub paper: Paper,
    /// `Print`'s `token`: the choices made, without asking again.
    pub token: u32,
}

/// Points per millimetre: the page setup's lengths are millimetres.
const PT_PER_MM: f64 = 72.0 / 25.4;

#[cfg(target_os = "linux")]
#[zbus::proxy(
    interface = "org.freedesktop.portal.Print",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait Print {
    fn prepare_print(
        &self,
        parent_window: &str,
        title: &str,
        settings: HashMap<&str, Value<'_>>,
        page_setup: HashMap<&str, Value<'_>>,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;

    fn print(
        &self,
        parent_window: &str,
        title: &str,
        fd: zbus::Fd<'_>,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn version(&self) -> zbus::Result<u32>;
}

/// The paper a page setup names, in points; A4 with GTK's margins for
/// what it leaves out. Landscape turns it.
pub fn paper_of(setup: &HashMap<String, f64>, landscape: bool) -> Paper {
    let pt = |key: &str, default: f32| {
        setup
            .get(key)
            .filter(|v| v.is_finite() && **v >= 0.0)
            .map_or(default, |mm| (mm * PT_PER_MM) as f32)
    };
    let a4 = Paper::A4;
    let (mut width, mut height) = (pt("Width", a4.width), pt("Height", a4.height));
    if landscape {
        std::mem::swap(&mut width, &mut height);
    }
    Paper {
        width,
        height,
        margins: [
            pt("MarginTop", a4.margins[0]),
            pt("MarginRight", a4.margins[1]),
            pt("MarginBottom", a4.margins[2]),
            pt("MarginLeft", a4.margins[3]),
        ],
    }
}

#[cfg(target_os = "linux")]
static TOKENS: AtomicU64 = AtomicU64::new(0);

/// A Request's answer: its `Response`, followed before asking (the
/// portal's documented way), on the path the token gives.
#[cfg(target_os = "linux")]
async fn asked<F>(
    connection: &zbus::Connection,
    ask: impl FnOnce(String) -> F,
) -> zbus::Result<(u32, HashMap<String, OwnedValue>)>
where
    F: std::future::Future<Output = zbus::Result<OwnedObjectPath>>,
{
    let token = format!(
        "owlprint{}_{}",
        std::process::id(),
        TOKENS.fetch_add(1, Ordering::Relaxed)
    );
    let sender = connection
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let request = crate::desktop::PortalRequestProxy::builder(connection)
        .path(format!(
            "/org/freedesktop/portal/desktop/request/{sender}/{token}"
        ))
        .build()
        .await?;
    let mut responses = request.receive_response().await?;
    ask(token).await?;
    let response = responses
        .next()
        .await
        .ok_or_else(|| zbus::Error::Failure("no response".into()))?;
    let args = response.args()?;
    Ok((args.response, args.results.clone()))
}

#[cfg(target_os = "linux")]
async fn connect(bus: Option<String>) -> Result<zbus::Connection, String> {
    let bus = bus.ok_or("no session bus")?;
    zbus::connection::Builder::address(bus.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())
}

/// Whether the desktop has the Print portal: it says its version.
#[cfg(target_os = "linux")]
pub async fn available(bus: Option<String>) -> bool {
    let Ok(connection) = connect(bus).await else {
        return false;
    };
    let Ok(portal) = PrintProxy::builder(&connection)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    else {
        return false;
    };
    match portal.version().await {
        Ok(_) => true,
        Err(e) => {
            tracing::info!(error = %e, "no Print portal: no Imprimer");
            false
        }
    }
}

/// The desktop's dialog: the paper and the token when the user chose to
/// print, none when they cancelled it.
#[cfg(target_os = "linux")]
pub async fn prepare(bus: Option<String>, title: String) -> Result<Option<Prepared>, String> {
    let connection = connect(bus).await?;
    let portal = PrintProxy::new(&connection)
        .await
        .map_err(|e| e.to_string())?;
    let (response, results) = asked(&connection, |token| {
        let portal = portal.clone();
        let title = title.clone();
        async move {
            let mut options: HashMap<&str, Value<'_>> = HashMap::new();
            options.insert("handle_token", Value::from(token));
            options.insert(
                "supported_output_file_formats",
                Value::from(vec!["pdf".to_owned()]),
            );
            portal
                .prepare_print("", &title, HashMap::new(), HashMap::new(), options)
                .await
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    if response != 0 {
        return Ok(None);
    }
    let token = results
        .get("token")
        .and_then(|v| u32::try_from(v).ok())
        .ok_or("no token")?;
    let setup: HashMap<String, OwnedValue> = results
        .get("page-setup")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| HashMap::try_from(v).ok())
        .unwrap_or_default();
    let landscape = setup
        .get("Orientation")
        .and_then(|v| <&str>::try_from(v).ok())
        .is_some_and(|o| o.contains("landscape"));
    let lengths: HashMap<String, f64> = setup
        .iter()
        .filter_map(|(k, v)| Some((k.clone(), f64::try_from(v).ok()?)))
        .collect();
    Ok(Some(Prepared {
        paper: paper_of(&lengths, landscape),
        token,
    }))
}

/// `pdf` to the printer the dialog chose, with its token.
#[cfg(target_os = "linux")]
pub async fn hand_over(
    bus: Option<String>,
    title: String,
    pdf: Vec<u8>,
    token: u32,
) -> Result<(), String> {
    let fd = tokio::task::spawn_blocking(move || sealed(&pdf))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let connection = connect(bus).await?;
    let portal = PrintProxy::new(&connection)
        .await
        .map_err(|e| e.to_string())?;
    let (response, _) = asked(&connection, |handle| {
        let portal = portal.clone();
        async move {
            let mut options: HashMap<&str, Value<'_>> = HashMap::new();
            options.insert("handle_token", Value::from(handle));
            options.insert("token", Value::from(token));
            portal.print("", &title, zbus::Fd::from(&fd), options).await
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    match response {
        0 | 1 => Ok(()),
        other => Err(format!("the portal answered {other}")),
    }
}

/// `bytes` in a memfd sealed against any change, read from its start.
#[cfg(target_os = "linux")]
fn sealed(bytes: &[u8]) -> std::io::Result<std::os::fd::OwnedFd> {
    use rustix::fs::{MemfdFlags, SealFlags};
    let fd = rustix::fs::memfd_create(
        "hocus-owl-print",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?;
    let mut file = std::fs::File::from(fd);
    std::io::Write::write_all(&mut file, bytes)?;
    std::io::Seek::rewind(&mut file)?;
    rustix::fs::fcntl_add_seals(
        &file,
        SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
    )?;
    Ok(file.into())
}

/// No portals off Linux yet: no "Imprimer".
#[cfg(not(target_os = "linux"))]
pub async fn available(_bus: Option<String>) -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub async fn prepare(_bus: Option<String>, _title: String) -> Result<Option<Prepared>, String> {
    Err("no portal on this system".to_owned())
}

#[cfg(not(target_os = "linux"))]
pub async fn hand_over(
    _bus: Option<String>,
    _title: String,
    _pdf: Vec<u8>,
    _token: u32,
) -> Result<(), String> {
    Err("no portal on this system".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_setup_s_millimetres_are_the_paper_s_points() {
        let setup: HashMap<String, f64> = [
            ("Width", 210.0),
            ("Height", 297.0),
            ("MarginTop", 10.0),
            ("MarginBottom", 10.0),
            ("MarginLeft", 5.0),
            ("MarginRight", 5.0),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let paper = paper_of(&setup, false);
        assert!((paper.width - 595.28).abs() < 0.1 && (paper.height - 841.89).abs() < 0.1);
        assert!((paper.margins[0] - 28.35).abs() < 0.1 && (paper.margins[3] - 14.17).abs() < 0.1);
        let turned = paper_of(&setup, true);
        assert_eq!((turned.width, turned.height), (paper.height, paper.width));
        assert_eq!(paper_of(&HashMap::new(), false), Paper::A4);
    }
}
