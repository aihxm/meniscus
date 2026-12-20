//! Weather from open-meteo.com, a free service without an account. The only part of Meniscus that uses
//! the internet, and only after the user has chosen a place.

use windows::Data::Json::JsonObject;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HSTRING, PCWSTR, Result, h, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub place: String,
    pub temperature: f32,
    pub high: f32,
    pub low: f32,
    /// Chance of rain today in percent.
    pub rain: u32,
    pub code: u32,
    pub day: bool,
    /// Hour of the day, temperature and code for the next hours.
    pub hours: Vec<(u32, f32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Partly,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}

/// Codes of the World Meteorological Organisation.
pub fn sky(code: u32) -> (Sky, &'static str) {
    match code {
        0 => (Sky::Clear, "Clear"),
        1 => (Sky::Partly, "Mostly clear"),
        2 => (Sky::Partly, "Partly cloudy"),
        3 => (Sky::Cloudy, "Cloudy"),
        45 | 48 => (Sky::Fog, "Fog"),
        51..=57 => (Sky::Rain, "Drizzle"),
        61..=67 => (Sky::Rain, "Rain"),
        71..=77 => (Sky::Snow, "Snow"),
        80..=82 => (Sky::Rain, "Showers"),
        85 | 86 => (Sky::Snow, "Snow showers"),
        95..=99 => (Sky::Storm, "Thunderstorm"),
        _ => (Sky::Cloudy, "Unknown"),
    }
}

/// A handle of WinHTTP that closes itself.
struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn new(h: *mut std::ffi::c_void) -> Result<Self> {
        if h.is_null() { Err(Error::from_thread()) } else { Ok(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Fetches a small JSON document over HTTPS. Certificates are checked by Windows.
fn get(host: &str, path: &str) -> Result<JsonObject> {
    const PORT: u16 = 443;
    let mut body = Vec::new();
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Meniscus"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 8000, 8000, 8000, 12_000)?;
        let server = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), PORT, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let mut chunk = [0u8; 4096];
        loop {
            let mut n = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr() as _, chunk.len() as u32, &mut n)?;
            body.extend_from_slice(&chunk[..n as usize]);
            if n == 0 || body.len() > 1 << 18 {
                break;
            }
        }
    }
    JsonObject::Parse(&HSTRING::from(String::from_utf8_lossy(&body).as_ref()))
}

/// Looks a place up by name, "Greenwich" or "Greenwich, UK". Returns its name with the country, and its
/// latitude and longitude.
pub fn locate(wish: &str) -> std::result::Result<(String, f64, f64), String> {
    let (name, country) = wish.split_once(',').map_or((wish.trim(), ""), |(n, c)| (n.trim(), c.trim()));
    let country = crate::utils::fold(if country.eq_ignore_ascii_case("uk") { "gb" } else { country });
    let encoded: String = name
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    let path =
        format!("/v1/search?name={encoded}&count={}&language=en&format=json", if country.is_empty() { 1 } else { 20 });
    let o = get("geocoding-api.open-meteo.com", &path)
        .map_err(|e| format!("The service did not answer. {}", e.message()))?;
    let hits = || -> Result<Vec<(String, f64, f64, bool)>> {
        let list = o.GetNamedArray(h!("results"))?;
        let mut out = Vec::new();
        for i in 0..list.Size()? {
            let r = list.GetObjectAt(i)?;
            let text = |k: &HSTRING| r.GetNamedString(k).map(|s| s.to_string()).unwrap_or_default();
            let fits = country.is_empty()
                || [h!("country"), h!("country_code"), h!("admin1")]
                    .iter()
                    .any(|k| crate::utils::fold(&text(k)).starts_with(&country));
            let code = text(h!("country_code"));
            let full = if code.is_empty() { text(h!("name")) } else { format!("{}, {code}", text(h!("name"))) };
            out.push((full, r.GetNamedNumber(h!("latitude"))?, r.GetNamedNumber(h!("longitude"))?, fits));
        }
        Ok(out)
    };
    let found = hits().unwrap_or_default().into_iter().find(|p| p.3);
    found.map(|p| (p.0, p.1, p.2)).ok_or_else(|| format!("“{wish}” is not known to open-meteo.com."))
}

/// Asks for the weather at a place. Blocks.
pub fn query(place: &str, lat: f64, lon: f64, fahrenheit: bool) -> Result<Weather> {
    let unit = if fahrenheit { "&temperature_unit=fahrenheit" } else { "" };
    // Two decimals are about a kilometre: enough for weather, and not an address.
    let path = format!(
        "/v1/forecast?latitude={lat:.2}&longitude={lon:.2}&current=temperature_2m,weather_code,is_day\
         &hourly=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &forecast_days=2&timezone=auto{unit}"
    );
    let o = get("api.open-meteo.com", &path)?;
    let now = o.GetNamedObject(h!("current"))?;
    let daily = o.GetNamedObject(h!("daily"))?;
    let first = |n: &HSTRING| daily.GetNamedArray(n).and_then(|a| a.GetNumberAt(0)).unwrap_or(0.0);
    let hourly = o.GetNamedObject(h!("hourly"))?;
    let (temps, codes) = (hourly.GetNamedArray(h!("temperature_2m"))?, hourly.GetNamedArray(h!("weather_code"))?);
    // "2026-12-20T14:15"
    let stamp = now.GetNamedString(h!("time"))?.to_string();
    let hour: u32 = stamp.get(11..13).and_then(|h| h.parse().ok()).unwrap_or(0);
    let hours = (hour + 1..hour + 7)
        .filter_map(|h| Some((h % 24, temps.GetNumberAt(h).ok()? as f32, codes.GetNumberAt(h).ok()? as u32)))
        .collect();
    Ok(Weather {
        place: place.to_owned(),
        temperature: now.GetNamedNumber(h!("temperature_2m"))? as f32,
        high: first(h!("temperature_2m_max")) as f32,
        low: first(h!("temperature_2m_min")) as f32,
        rain: first(h!("precipitation_probability_max")) as u32,
        code: now.GetNamedNumber(h!("weather_code"))? as u32,
        day: now.GetNamedNumber(h!("is_day"))? > 0.5,
        hours,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uses the internet with a neutral place.
    #[test]
    #[ignore]
    fn the_service_answers() {
        unsafe {
            let _ =
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let (name, lat, lon) = locate("Greenwich, UK").unwrap();
        assert_eq!(name, "Greenwich, GB");
        let w = query(&name, lat, lon, false).unwrap();
        println!("{w:?}");
        assert!(w.temperature > -60.0 && w.temperature < 60.0 && w.hours.len() == 6);
        assert!(locate("qqzzxxqqzz").is_err());
    }
}
