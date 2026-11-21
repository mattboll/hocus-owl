//! Spike 11: hocus-owl's MCP server over a fake store of invented mail.
//!
//!   hocus-owl-spike seed STORE                 the invented mail
//!   hocus-owl-spike mcp --store STORE --agent NAME   the server, on stdio
//!   hocus-owl-spike add STORE ACCOUNT SUBJECT  a new mail arrives
//!   hocus-owl-spike undo STORE                 the window's "Annuler"
//!   hocus-owl-spike rights STORE ACCOUNT READ DO   the account's settings

mod server;
mod store;
mod visible;

use anyhow::{Context, Result, bail};
use rmcp::ServiceExt;
use serde_json::json;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).cloned().context("missing argument");
    match args.first().map(String::as_str) {
        Some("seed") => store::seed(&store::open(&PathBuf::from(arg(1)?))?),
        Some("add") => {
            let db = store::open(&PathBuf::from(arg(1)?))?;
            let (account, subject) = (arg(2)?, arg(3)?);
            store::add_mail(
                &db,
                &store::NewMail {
                    account: &account,
                    conv: &format!("new-{}", store::now()),
                    from_name: "Claire Dumas",
                    from_addr: "claire.dumas@ondine.example",
                    to: "alex.martin@ondine.example",
                    subject: &subject,
                    date: store::now(),
                    html: "<p>Un nouveau mail.</p>",
                    auth: "spf=pass dkim=pass dmarc=pass",
                    attachments: json!([]),
                    unread: true,
                    set_apart: None,
                },
            )?;
            Ok(())
        }
        Some("undo") => {
            println!(
                "{}",
                store::undo_last(&store::open(&PathBuf::from(arg(1)?))?)?
            );
            Ok(())
        }
        Some("rights") => {
            let db = store::open(&PathBuf::from(arg(1)?))?;
            db.execute(
                "UPDATE accounts SET read=?2, act=?3 WHERE id=?1",
                rusqlite::params![arg(2)?, arg(3)?, arg(4)?],
            )?;
            Ok(())
        }
        Some("mcp") => {
            let mut store_dir = None;
            let mut agent = "assistant".to_string();
            let mut it = args.iter().skip(1);
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--store" => store_dir = it.next().cloned(),
                    "--agent" => agent = it.next().cloned().context("--agent NAME")?,
                    other => bail!("unknown argument {other}"),
                }
            }
            let dir = PathBuf::from(store_dir.context("--store DIR")?);
            let service = server::Mail::new(dir, agent)?
                .serve(rmcp::transport::stdio())
                .await?;
            service.waiting().await?;
            Ok(())
        }
        _ => bail!(
            "usage: seed STORE | mcp --store STORE --agent NAME | add STORE ACCOUNT SUBJECT | undo STORE | rights STORE ACCOUNT READ DO"
        ),
    }
}
