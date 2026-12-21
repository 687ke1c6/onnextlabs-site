//! statements-iq core: read bank statements, give rows their ids and labels, and append them to a Google
//! Sheets tab. Used by the CLI and the web server.

pub mod fnb_pdf;
pub mod google;
pub mod googlesheet_csv;
pub mod hash;
pub mod id;
pub mod labels;
pub mod oauth;
pub mod row;
pub mod sb_csv;
pub mod sb_home_loan_pdf;
pub mod sb_pdf;
pub mod sb_pdf_csv;
pub mod statement;
pub mod upload;
