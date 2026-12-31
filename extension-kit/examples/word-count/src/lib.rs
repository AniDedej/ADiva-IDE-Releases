// SPDX-License-Identifier: MIT-0
//! Counts the words in a project file.

wit_bindgen::generate!({ path: "wit", world: "plugin" });

use adiva::plugin::project_read::read_file;

struct WordCount;

impl Guest for WordCount {
    fn activate() -> Result<(), String> {
        Ok(())
    }

    fn run_command(id: String, args: String) -> Result<String, String> {
        match id.as_str() {
            "count-words" => {
                let path = args.trim();
                if path.is_empty() {
                    return Err("Open a file to count its words.".to_string());
                }
                let text = read_file(path).map_err(|error| error.message)?;
                let words = text.split_whitespace().count();
                Ok(format!("{path}: {words} words"))
            }
            other => Err(format!("unknown command `{other}`")),
        }
    }
}

export!(WordCount);
