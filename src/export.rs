//! Export format generators.
//!
//! Converts session data to CSV, GPX, JSON, and other formats.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::codec::Decoder;
use crate::types::{
    ExportError, ExportFormat, ExportOptions, ExportResult, RawSample,
};

/// Gravity constant
const G: f32 = 9.80665;

/// Export a session to the specified format
pub fn export_session(
    session_path: &str,
    export_dir: &str,
    options: &ExportOptions,
) -> Result<ExportResult, ExportError> {
    // Read session
    let file = File::open(session_path).map_err(|e| ExportError::Io(e.to_string()))?;
    let mut decoder = Decoder::new(std::io::BufReader::new(file));
    let (meta, samples) = decoder.read_samples()?;

    // Generate output filename
    let extension = format_extension(options.format);
    let output_path = Path::new(export_dir).join(format!("{}.{}", meta.id, extension));

    // Create output file
    let output_file = File::create(&output_path).map_err(|e| ExportError::Io(e.to_string()))?;
    let mut writer = BufWriter::new(output_file);

    // Write based on format
    match options.format {
        ExportFormat::Csv => write_csv(&mut writer, &samples, options)?,
        ExportFormat::CsvDecimated => write_csv_decimated(&mut writer, &samples, options)?,
        ExportFormat::Gpx => write_gpx(&mut writer, &meta.id, &samples, options)?,
        ExportFormat::Json => write_json(&mut writer, &samples, options)?,
        ExportFormat::Binary => {
            // Just copy the original file
            std::fs::copy(session_path, &output_path)
                .map_err(|e| ExportError::Io(e.to_string()))?;
        }
    }

    writer.flush().map_err(|e| ExportError::Io(e.to_string()))?;

    let size = std::fs::metadata(&output_path)
        .map(|m| m.len())
        .unwrap_or(0);

    Ok(ExportResult {
        path: output_path.to_string_lossy().to_string(),
        size,
        mime_type: format_mime_type(options.format).to_string(),
    })
}

/// Get file extension for format
pub fn format_extension(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Csv | ExportFormat::CsvDecimated => "csv",
        ExportFormat::Gpx => "gpx",
        ExportFormat::Json => "json",
        ExportFormat::Binary => "trs",
    }
}

/// Get MIME type for format
pub fn format_mime_type(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Csv | ExportFormat::CsvDecimated => "text/csv",
        ExportFormat::Gpx => "application/gpx+xml",
        ExportFormat::Json => "application/json",
        ExportFormat::Binary => "application/octet-stream",
    }
}

fn write_csv<W: Write>(
    writer: &mut W,
    samples: &[RawSample],
    options: &ExportOptions,
) -> Result<(), ExportError> {
    // Header
    if options.include_raw_timestamps {
        writeln!(writer, "seq,sensor_ns,system_ns,ax,ay,az,gx,gy,gz,g_total")
    } else {
        writeln!(writer, "time_s,ax,ay,az,gx,gy,gz,g_total")
    }
    .map_err(|e| ExportError::Io(e.to_string()))?;

    let start_ns = samples.first().map(|s| s.sensor_ns).unwrap_or(0);

    for sample in samples {
        let g_total = (sample.ax * sample.ax + sample.ay * sample.ay + sample.az * sample.az).sqrt() / G;

        if options.include_raw_timestamps {
            writeln!(
                writer,
                "{},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.3}",
                sample.seq,
                sample.sensor_ns,
                sample.system_ns,
                sample.ax,
                sample.ay,
                sample.az,
                if sample.gx.is_nan() { 0.0 } else { sample.gx },
                if sample.gy.is_nan() { 0.0 } else { sample.gy },
                if sample.gz.is_nan() { 0.0 } else { sample.gz },
                g_total,
            )
        } else {
            let time_s = (sample.sensor_ns - start_ns) as f64 / 1e9;
            writeln!(
                writer,
                "{:.6},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.3}",
                time_s,
                sample.ax,
                sample.ay,
                sample.az,
                if sample.gx.is_nan() { 0.0 } else { sample.gx },
                if sample.gy.is_nan() { 0.0 } else { sample.gy },
                if sample.gz.is_nan() { 0.0 } else { sample.gz },
                g_total,
            )
        }
        .map_err(|e| ExportError::Io(e.to_string()))?;
    }

    Ok(())
}

fn write_csv_decimated<W: Write>(
    writer: &mut W,
    samples: &[RawSample],
    options: &ExportOptions,
) -> Result<(), ExportError> {
    // Decimate to ~10Hz
    let decimation_factor = (samples.len() / 10).max(1);
    let decimated: Vec<_> = samples.iter().step_by(decimation_factor).cloned().collect();
    write_csv(writer, &decimated, options)
}

fn write_gpx<W: Write>(
    writer: &mut W,
    session_id: &str,
    samples: &[RawSample],
    options: &ExportOptions,
) -> Result<(), ExportError> {
    writeln!(
        writer,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="TrackRecord">
  <metadata>
    <name>{}</name>
  </metadata>
  <trk>
    <name>{}</name>
    <trkseg>"#,
        session_id, session_id
    )
    .map_err(|e| ExportError::Io(e.to_string()))?;

    // GPX requires location data
    if let Some(loc) = &options.location {
        let start_ns = samples.first().map(|s| s.sensor_ns).unwrap_or(0);

        for sample in samples {
            let time_s = (sample.sensor_ns - start_ns) as f64 / 1e9;
            let g_total =
                (sample.ax * sample.ax + sample.ay * sample.ay + sample.az * sample.az).sqrt() / G;

            writeln!(
                writer,
                r#"      <trkpt lat="{}" lon="{}">
        <ele>{}</ele>
        <extensions>
          <trackrecord:g>{:.3}</trackrecord:g>
          <trackrecord:time>{:.3}</trackrecord:time>
        </extensions>
      </trkpt>"#,
                loc.latitude,
                loc.longitude,
                loc.altitude.unwrap_or(0.0),
                g_total,
                time_s,
            )
            .map_err(|e| ExportError::Io(e.to_string()))?;
        }
    }

    writeln!(
        writer,
        r#"    </trkseg>
  </trk>
</gpx>"#
    )
    .map_err(|e| ExportError::Io(e.to_string()))?;

    Ok(())
}

fn write_json<W: Write>(
    writer: &mut W,
    samples: &[RawSample],
    _options: &ExportOptions,
) -> Result<(), ExportError> {
    let start_ns = samples.first().map(|s| s.sensor_ns).unwrap_or(0);

    writeln!(writer, r#"{{"samples":["#).map_err(|e| ExportError::Io(e.to_string()))?;

    for (i, sample) in samples.iter().enumerate() {
        let time_s = (sample.sensor_ns - start_ns) as f64 / 1e9;
        let g_total =
            (sample.ax * sample.ax + sample.ay * sample.ay + sample.az * sample.az).sqrt() / G;

        let comma = if i < samples.len() - 1 { "," } else { "" };
        writeln!(
            writer,
            r#"  {{"t":{:.6},"ax":{:.4},"ay":{:.4},"az":{:.4},"g":{:.3}}}{}"#,
            time_s, sample.ax, sample.ay, sample.az, g_total, comma
        )
        .map_err(|e| ExportError::Io(e.to_string()))?;
    }

    writeln!(writer, r#"]}}"#).map_err(|e| ExportError::Io(e.to_string()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_extension() {
        assert_eq!(format_extension(ExportFormat::Csv), "csv");
        assert_eq!(format_extension(ExportFormat::Gpx), "gpx");
        assert_eq!(format_extension(ExportFormat::Json), "json");
    }

    #[test]
    fn test_format_mime_type() {
        assert_eq!(format_mime_type(ExportFormat::Csv), "text/csv");
        assert_eq!(format_mime_type(ExportFormat::Json), "application/json");
    }
}
