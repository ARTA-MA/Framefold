use std::collections::HashMap;

/// Each process reports its share of a physical engine. Distinct engines can
/// work simultaneously, so overall utilization is the busiest engine.
fn busiest_engine(readings: impl IntoIterator<Item = (String, f64)>) -> Option<f64> {
    let mut totals = HashMap::<String, f64>::new();
    for (name, value) in readings {
        let Some((_, engine)) = name.split_once("_luid_") else {
            continue;
        };
        let Some((key, _)) = engine.split_once("_engtype_") else {
            continue;
        };
        if !value.is_finite() || value < 0.0 {
            continue;
        }
        *totals.entry(key.to_owned()).or_default() += value;
    }
    totals.into_values().reduce(f64::max).map(|p| p.min(100.0))
}

#[cfg(windows)]
mod native {
    use super::busiest_engine;
    use std::{mem, ptr, slice, thread, time::Duration};
    use windows_sys::Win32::System::Performance::*;

    struct Query {
        handle: isize,
        counter: isize,
    }
    impl Drop for Query {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.handle);
            }
        }
    }
    impl Query {
        fn open() -> Option<Self> {
            let mut handle = 0;
            let path: Vec<u16> = r"\GPU Engine(*)\Utilization Percentage"
                .encode_utf16()
                .chain([0])
                .collect();
            unsafe {
                if PdhOpenQueryW(ptr::null(), 0, &mut handle) != 0 {
                    return None;
                }
                let mut query = Self { handle, counter: 0 };
                if PdhAddEnglishCounterW(handle, path.as_ptr(), 0, &mut query.counter) != 0 {
                    return None;
                }
                // A rate needs two collections separated in time.
                PdhCollectQueryData(handle);
                Some(query)
            }
        }
        fn sample(&self) -> Option<f64> {
            unsafe {
                if PdhCollectQueryData(self.handle) != 0 {
                    return None;
                }
                let mut bytes = 0;
                let mut count = 0;
                let read = |size: &mut u32, count: &mut u32, items| {
                    PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, size, count, items)
                };
                if read(&mut bytes, &mut count, ptr::null_mut()) != PDH_MORE_DATA || bytes == 0 {
                    return None;
                }
                // The provider returns aligned records followed by their UTF-16 names.
                let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
                let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                if read(&mut bytes, &mut count, items) != 0 {
                    return None;
                }
                let end = buffer.as_ptr() as usize + buffer.len() * 8;
                if count as usize > buffer.len() * 8 / mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
                {
                    return None;
                }
                let readings = slice::from_raw_parts(items, count as usize)
                    .iter()
                    .filter_map(|item| {
                        let value = item.FmtValue;
                        if !matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) {
                            return None;
                        }
                        let name = item.szName as usize;
                        if name < items as usize || name >= end || name % 2 != 0 {
                            return None;
                        }
                        let chars = slice::from_raw_parts(item.szName, (end - name) / 2);
                        let len = chars.iter().position(|&c| c == 0)?;
                        Some((
                            String::from_utf16_lossy(&chars[..len]),
                            value.Anonymous.doubleValue,
                        ))
                    });
                busiest_engine(readings)
            }
        }
    }

    pub fn monitor(mut publish: impl FnMut(Option<f64>) -> bool) {
        let mut query = None;
        let mut failures = 0;
        loop {
            if query.is_none() && failures % 10 == 0 {
                query = Query::open();
            }
            thread::sleep(Duration::from_secs(1));
            let reading = query.as_ref().and_then(Query::sample);
            if !publish(reading) {
                break;
            }
            if reading.is_some() {
                failures = 0;
            } else {
                failures = (failures + 1) % 10;
                if failures == 0 {
                    query = None;
                }
            }
        }
    }
}
#[cfg(windows)]
pub use native::monitor;

#[cfg(test)]
mod tests {
    use super::*;
    fn item(pid: u32, adapter: u32, engine: u32, value: f64) -> (String, f64) {
        (
            format!("pid_{pid}_luid_0x0000_0x{adapter:04x}_phys_0_eng_{engine}_engtype_3D"),
            value,
        )
    }
    #[test]
    fn sums_processes_per_engine_and_selects_busiest_across_adapters() {
        assert_eq!(
            busiest_engine([
                item(1, 1, 0, 20.),
                item(2, 1, 0, 30.),
                item(1, 2, 0, 45.),
                item(2, 1, 1, 18.)
            ]),
            Some(50.)
        );
    }
    #[test]
    fn distinguishes_idle_from_unavailable_and_caps_at_100() {
        assert_eq!(busiest_engine([item(1, 1, 0, 0.)]), Some(0.));
        assert_eq!(
            busiest_engine([item(1, 1, 0, f64::NAN), ("bad".into(), 5.)]),
            None
        );
        assert_eq!(busiest_engine([item(1, 1, 0, 101.)]), Some(100.));
    }
}
