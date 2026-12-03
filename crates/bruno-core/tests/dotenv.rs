use bruno_core::dotenv;
use bruno_core::interpolate::interpolate;
use bruno_core::net::build_vars;
use serde_json::{json, Value as J};
use std::fs;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bruno-rs-dotenv-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn create_list_save_delete_roundtrip() {
    let dir = temp_dir("crud");
    assert!(dotenv::create(&dir, ".env").is_ok());
    assert!(dotenv::create(&dir, ".env").is_err(), "重复创建应报错");

    let variables = json!([
        { "name": "TOKEN", "value": "abc" },
        { "name": "MULTI", "value": "a\nb" }
    ]);
    let variables = variables.as_array().unwrap();
    dotenv::write(&dir, ".env", &dotenv::serialize(variables)).unwrap();

    let files = dotenv::list(&dir);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["filename"], json!(".env"));
    assert_eq!(files[0]["variables"][0]["name"], json!("TOKEN"));
    assert_eq!(files[0]["variables"][1]["value"], json!("a\nb"));

    dotenv::write(&dir, ".env.local", "TOKEN=local\nOTHER=2\n").unwrap();
    let files = dotenv::list(&dir);
    assert_eq!(files[0]["filename"], json!(".env"), ".env 必须排最前");
    let env = dotenv::process_env(&files);
    assert_eq!(env["TOKEN"], json!("abc"), "主 .env 覆盖 .env.local");
    assert_eq!(env["OTHER"], json!("2"));

    dotenv::delete(&dir, ".env.local").unwrap();
    assert_eq!(dotenv::list(&dir).len(), 1);
    dotenv::delete(&dir, ".env").unwrap();
    assert!(dotenv::list(&dir).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn filename_cannot_escape_collection_directory() {
    let dir = temp_dir("safety");
    assert!(dotenv::write(&dir, "../outside.env", "X=1").is_err());
    assert!(dotenv::write(&dir, ".env/../outside", "X=1").is_err());
    assert!(dir.join("outside.env").exists() == false);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn process_env_variables_interpolate_dotenv_values() {
    let collection: J = json!({
        "workspaceProcessEnvVariables": { "BASE": "https://workspace" },
        "processEnvVariables": { "TOKEN": "from-dotenv", "BASE": "https://collection" },
        "root": { "request": { "vars": { "req": [] } } }
    });
    let vars = build_vars(&collection, None, None, None);
    assert_eq!(
        interpolate("{{process.env.TOKEN}}@{{process.env.BASE}}", &vars),
        "from-dotenv@https://collection"
    );
    // 普通变量不受前缀层影响
    assert_eq!(interpolate("{{TOKEN}}", &vars), "{{TOKEN}}");
}

#[test]
fn missing_process_env_variable_stays_unresolved() {
    let vars = build_vars(&json!({}), None, None, None);
    assert_eq!(interpolate("{{process.env.BRNO_RS_MISSING}}", &vars), "{{process.env.BRNO_RS_MISSING}}");
}
