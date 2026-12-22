//! `antea-cli probe <FILE>` (T04-02).

use std::path::Path;

use crate::app::App;
use crate::exit::{CliError, CliResult, Code};

pub async fn run(app: App, _file: &Path) -> CliResult<()> {
    app.shutdown().await;
    Err(CliError::new(
        Code::Failure,
        "`probe` aún no está implementado",
    ))
}
