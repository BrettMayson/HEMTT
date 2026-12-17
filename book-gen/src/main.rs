use mdbook_preprocessor::{book::BookItem, parse_input};

mod commands;
mod highlight;
mod lints;
mod seo;
mod utilities;

fn main() {
    if std::env::args().nth(1) == Some("supports".to_string()) {
        highlight::run();
        commands::summary_commands();
        commands::summary_utilities();
        return;
    }

    // Run after `mdbook build`, with the folder it built
    if std::env::args().nth(1) == Some("finish".to_string()) {
        let root = std::env::args().nth(2).expect("missing book folder");
        seo::run(std::path::Path::new(&root));
        return;
    }

    let (_ctx, mut book) = parse_input(std::io::stdin()).expect("failed to parse book");

    for section in &mut book.items {
        if let BookItem::Chapter(chapter) = section {
            if chapter.name == "Lints" {
                lints::run(chapter);
            } else if chapter.name == "Commands" {
                commands::run(chapter);
            } else if chapter.name == "Utilities" {
                utilities::run(chapter);
            }
        }
    }

    serde_json::to_writer(std::io::stdout(), &book).expect("failed to write book");
}
