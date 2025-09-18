use anyhow::Result;
use serde_yaml::Value;
use std::path::Path;

pub fn load_config<P: AsRef<Path>>(path: P) -> Result<Value> {
    let contents = std::fs::read_to_string(path)?;
    let config: Value = serde_yaml::from_str(&contents)?;
    Ok(config)
}