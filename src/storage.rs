use crate::model::{ClipKind, Project};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

fn data_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(x).join("reckoner-daw")
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join(".local/share/reckoner-daw")
    }
}

fn takes_dir() -> PathBuf {
    data_dir().join("takes")
}

pub fn save_project(project: &Project) -> io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join("project.json.tmp");
    let final_path = dir.join("project.json");
    let json = serde_json::to_vec_pretty(project).map_err(io::Error::other)?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &final_path)?;
    Ok(())
}

pub fn load_project() -> Option<Project> {
    let data = fs::read(data_dir().join("project.json")).ok()?;
    serde_json::from_slice(&data).ok()
}

pub fn save_take(id: u64, samples: &[f32]) -> io::Result<()> {
    let dir = takes_dir();
    fs::create_dir_all(&dir)?;
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    let tmp = dir.join(format!("{id}.f32.tmp"));
    let final_path = dir.join(format!("{id}.f32"));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, &final_path)?;
    Ok(())
}

pub fn load_takes(project: &Project) -> HashMap<u64, Arc<Vec<f32>>> {
    let mut ids = HashSet::new();
    let mut max_id = 0u64;
    for c in &project.clips {
        if let ClipKind::Audio { take, .. } = &c.kind {
            ids.insert(*take);
            max_id = max_id.max(*take);
        }
    }
    let mut out = HashMap::new();
    for id in ids {
        if let Ok(bytes) = fs::read(takes_dir().join(format!("{id}.f32"))) {
            let samples: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect();
            out.insert(id, Arc::new(samples));
        }
    }
    let _ = max_id;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_and_take_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("daw-store-test-{}", std::process::id()));
        let old = std::env::var_os("XDG_DATA_HOME");
        unsafe { std::env::set_var("XDG_DATA_HOME", &tmp) };
        let mut p = Project::default();
        p.master_gain = 0.42;
        save_project(&p).unwrap();
        let back = load_project().unwrap();
        assert!((back.master_gain - 0.42).abs() < 1e-6);
        assert_eq!(back.tracks.len(), 2);
        save_take(99, &[0.1, -0.2, 0.3]).unwrap();
        let loaded = fs::read(takes_dir().join("99.f32")).unwrap();
        let samples: Vec<f32> = loaded
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        assert_eq!(samples, vec![0.1, -0.2, 0.3]);
        unsafe {
            match old {
                Some(v) => std::env::set_var("XDG_DATA_HOME", v),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}
