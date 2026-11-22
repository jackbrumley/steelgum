use std::error::Error;
use std::ffi::OsStr;
use std::process::Command;

pub fn build_command(cargo: &OsStr) -> Result<Command, Box<dyn Error>> {
    let (available, jobs) = cpu_budget()?;
    let mut command = restricted_command(cargo, jobs)?;
    command.args(["build", "--jobs", &jobs.to_string()]);
    if cfg!(target_os = "linux") {
        if available == 1 {
            eprintln!("Desktop build: one logical CPU available, using one job at lower priority.");
        } else {
            eprintln!(
                "Desktop build: at most {jobs} of {available} logical CPUs, at lower priority."
            );
        }
    } else {
        eprintln!("Desktop build: {jobs} Cargo jobs for {available} logical CPUs.");
    }
    Ok(command)
}

/// Run a headless game check with the same Linux CPU affinity and priority as builds.
pub fn playtest_command(runner: &OsStr) -> Result<Command, Box<dyn Error>> {
    let (_, jobs) = cpu_budget()?;
    restricted_command(runner, jobs)
}

fn cpu_budget() -> Result<(usize, usize), Box<dyn Error>> {
    let available = std::thread::available_parallelism()?.get();
    let maximum = (available / 2).max(1);
    let jobs = match std::env::var("STEELGUM_BUILD_CPUS") {
        Ok(value) => value
            .parse::<std::num::NonZeroUsize>()
            .map_err(|_| "STEELGUM_BUILD_CPUS must be a positive whole number")?
            .get()
            .min(maximum),
        Err(std::env::VarError::NotPresent) => maximum,
        Err(error) => return Err(error.into()),
    };
    Ok((available, jobs))
}

#[cfg(target_os = "linux")]
fn restricted_command(program: &OsStr, jobs: usize) -> Result<Command, Box<dyn Error>> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let allowed = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))
        .ok_or("Linux did not report the build process's allowed CPUs")?;
    let cpus = cpu_list(allowed.trim(), jobs)?;
    let mut command = Command::new("taskset");
    command
        .args(["--cpu-list", &cpus, "nice", "-n", "10"])
        .arg(program);
    Ok(command)
}

#[cfg(not(target_os = "linux"))]
fn restricted_command(program: &OsStr, _jobs: usize) -> Result<Command, Box<dyn Error>> {
    Ok(Command::new(program))
}

#[cfg(target_os = "linux")]
fn cpu_list(allowed: &str, limit: usize) -> Result<String, Box<dyn Error>> {
    let mut selected = Vec::new();
    for entry in allowed.split(',') {
        let (start, end) = entry.split_once('-').unwrap_or((entry, entry));
        let (start, end) = (start.parse::<usize>()?, end.parse::<usize>()?);
        if start > end {
            return Err("Linux reported an invalid CPU range".into());
        }
        selected.extend(
            (start..=end)
                .take(limit - selected.len())
                .map(|cpu| cpu.to_string()),
        );
        if selected.len() == limit {
            return Ok(selected.join(","));
        }
    }
    Err("Linux reported fewer allowed CPUs than the build budget".into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::cpu_list;

    #[test]
    fn uses_only_allowed_cpus_and_handles_sparse_affinity() {
        assert_eq!(cpu_list("2,5-8,12", 3).unwrap(), "2,5,6");
        assert_eq!(cpu_list("3-6", 2).unwrap(), "3,4");
        assert_eq!(cpu_list("7", 1).unwrap(), "7");
        assert!(cpu_list("7", 2).is_err());
    }
}
