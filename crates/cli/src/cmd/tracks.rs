//! `antea-cli tracks <FILE>` (T04-02).

use std::path::Path;

use crate::app::App;
use crate::exit::{CliError, CliResult, Code};

pub async fn run(app: App, _file: &Path, _json: bool) -> CliResult<()> {
    app.shutdown().await;
    Err(CliError::new(
        Code::Failure,
        "`tracks` aún no está implementado",
    ))
}
