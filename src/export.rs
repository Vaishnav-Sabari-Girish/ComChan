use crate::config::{ChartType, ExportFormat, ExportMode};
use crate::serial::get_timestamp;
use image::{ImageFormat, RgbImage, codecs::jpeg::JpegEncoder};
use plotters::coord::Shift;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};
use std::collections::HashMap;
use std::error::Error;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader};
use std::io::{BufWriter, Write};
use std::path::Path;

// A soft dark grey looks better than blindingly pure black for backgrounds
const DARK_BG: RGBColor = RGBColor(30, 30, 30);
const DARK_GRID: RGBColor = RGBColor(80, 80, 80);
const HIST_BINS: usize = 24;
const EXPORT_SIZE: (u32, u32) = (1200, 720);
const JPEG_QUALITY: u8 = 95;
const MARK_COLOR: RGBColor = RGBColor(255, 140, 0);

// A labelled point in time, with 'x' being the sample number
pub struct Mark {
    pub x: f64,
    pub label: String,
}

pub fn clean_label(label: &str) -> String {
    label.chars().filter(|c| !c.is_control()).take(40).collect()
}

/// First row where the span `start..end` is free, claiming it
pub fn free_row(rows: &mut [Vec<(i32, i32)>], start: i32, end: i32) -> Option<usize> {
    let row = rows
        .iter()
        .position(|taken| taken.iter().all(|&(s, e)| end <= s || start >= e))?;
    rows[row].push((start, end));
    Some(row)
}

#[allow(clippy::too_many_arguments)]
pub fn export_plot(
    data: &HashMap<String, Vec<(f64, f64)>>,
    marks: &[Mark],
    basename: &str,
    formats: &[ExportFormat],
    sensor_order: &[String],
    plot_title: &str,
    is_dark_mode: bool,
    chart_type: ChartType,
) -> Result<Vec<String>, Box<dyn Error>> {
    // Raster formats share one rendering, created on first use
    let mut raster: Option<RgbImage> = None;
    let mut written = Vec::new();

    for &format in formats {
        let filename = format!("{}.{}", basename, format.extension());

        if format == ExportFormat::Svg {
            let root = SVGBackend::new(&filename, EXPORT_SIZE).into_drawing_area();
            draw_chart(
                &root,
                data,
                marks,
                sensor_order,
                plot_title,
                is_dark_mode,
                chart_type.clone(),
            )?;
        } else {
            let image = match raster.take() {
                Some(image) => image,
                None => {
                    let mut image = RgbImage::new(EXPORT_SIZE.0, EXPORT_SIZE.1);
                    {
                        let root =
                            BitMapBackend::with_buffer(&mut image, EXPORT_SIZE).into_drawing_area();
                        draw_chart(
                            &root,
                            data,
                            marks,
                            sensor_order,
                            plot_title,
                            is_dark_mode,
                            chart_type.clone(),
                        )?;
                    }
                    image
                }
            };
            save_raster(&image, &filename, format)?;
            raster = Some(image);
        }
        written.push(filename);
    }
    Ok(written)
}

/// Export according to mode. solo is the sensor the chart is limited to, if any.
#[allow(clippy::too_many_arguments)]
pub fn export_plot_with_mode(
    mode: ExportMode,
    solo: Option<&str>,
    data: &HashMap<String, Vec<(f64, f64)>>,
    marks: &[Mark],
    basename: &str,
    formats: &[ExportFormat],
    sensor_order: &[String],
    plot_title: &str,
    is_dark_mode: bool,
    chart_type: ChartType,
) -> Result<Vec<String>, Box<dyn Error>> {
    // One image holding a single stream. The full sensor_order is passed on
    // so that the stream keeps the color it has in the combined image
    let export_one = |index: usize, name: &str| {
        let series = data.get(name).ok_or("No data to export")?;
        let only = HashMap::from([(name.to_string(), series.clone())]);
        // Sensor names come from the device, so keep them safe for a filename
        let safe_name: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(64)
            .collect();

        export_plot(
            &only,
            marks,
            &format!("{basename}_{}_{safe_name}", index + 1),
            formats,
            sensor_order,
            &format!("{plot_title} - {name}"),
            is_dark_mode,
            chart_type.clone(),
        )
    };

    match (mode, solo) {
        (ExportMode::Separate, _) => {
            let mut written = Vec::new();
            for (index, name) in sensor_order.iter().enumerate() {
                if data.get(name).is_some_and(|series| !series.is_empty()) {
                    written.extend(export_one(index, name)?);
                }
            }
            if written.is_empty() {
                return Err("No data to export".into());
            }
            Ok(written)
        }
        (ExportMode::Current, Some(name)) => {
            let index = sensor_order
                .iter()
                .position(|n| n == name)
                .ok_or("No data to export")?;
            export_one(index, name)
        }
        // `All`, or `Current` while every stream is on screen
        _ => export_plot(
            data,
            marks,
            basename,
            formats,
            sensor_order,
            plot_title,
            is_dark_mode,
            chart_type,
        ),
    }
}

fn save_raster(
    image: &RgbImage,
    filename: &str,
    format: ExportFormat,
) -> Result<(), Box<dyn Error>> {
    match format {
        ExportFormat::Png => image.save_with_format(filename, ImageFormat::Png)?,
        ExportFormat::Webp => image.save_with_format(filename, ImageFormat::WebP)?,
        ExportFormat::Jpeg => {
            let mut writer = BufWriter::new(File::create(filename)?);
            image.write_with_encoder(JpegEncoder::new_with_quality(&mut writer, JPEG_QUALITY))?;
            writer.flush()?;
        }
        ExportFormat::Svg => return Err("SVG is not a raster format".into()),
    }
    Ok(())
}

fn draw_chart<DB: DrawingBackend>(
    root: &DrawingArea<DB, Shift>,
    data: &HashMap<String, Vec<(f64, f64)>>,
    marks: &[Mark],
    sensor_order: &[String],
    plot_title: &str,
    is_dark_mode: bool,
    chart_type: ChartType,
) -> Result<(), Box<dyn Error>>
where
    DB::ErrorType: 'static,
{
    if data.is_empty() {
        return Err("No data to export".into());
    }

    let hist_data: HashMap<String, Vec<(f64, f64)>> = if matches!(chart_type, ChartType::Hist) {
        build_histogram_data(data, sensor_order)
    } else {
        HashMap::new()
    };

    let plot_data: &HashMap<String, Vec<(f64, f64)>> = if matches!(chart_type, ChartType::Hist) {
        &hist_data
    } else {
        data
    };

    if plot_data.is_empty() || plot_data.values().all(|s| s.is_empty()) {
        return Err("No data to export".into());
    }

    // 1. Set Background Color
    if is_dark_mode {
        root.fill(&DARK_BG)?;
    } else {
        root.fill(&WHITE)?;
    }

    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for series in plot_data.values() {
        for &(x, y) in series {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }

            if x < min_x {
                min_x = x;
            }
            if x > max_x {
                max_x = x;
            }
            if y < min_y {
                min_y = y;
            }
            if y > max_y {
                max_y = y;
            }
        }
    }

    if !min_x.is_finite() || !max_x.is_finite() || !min_y.is_finite() || !max_y.is_finite() {
        return Err("No finite data points to export".into());
    }

    if matches!(chart_type, ChartType::Bar | ChartType::Hist) {
        min_y = min_y.min(0.0);
        max_y = max_y.max(0.0);
    }

    // Padding in Y-axis
    let y_padding = (max_y - min_y).abs() * 0.1;
    let min_y = if matches!(chart_type, ChartType::Bar | ChartType::Hist) && min_y >= 0.0 {
        0.0
    } else {
        min_y - y_padding
    };
    let max_y = max_y + y_padding;

    let x_range = max_x - min_x;
    let (min_x, max_x) = if x_range == 0.0 {
        (min_x - 1.0, max_x + 1.0)
    } else {
        (min_x, max_x)
    };

    let bar_half = {
        let span = (max_x - min_x).abs().max(1.0);
        let n = plot_data
            .values()
            .map(|s| s.len())
            .max()
            .unwrap_or(1)
            .max(1);
        (span / (n as f64 * 2.5)).max(span * 0.002)
    };

    let (min_x, max_x) = if matches!(chart_type, ChartType::Bar | ChartType::Hist) {
        (min_x - bar_half, max_x + bar_half)
    } else {
        (min_x, max_x)
    };

    // 2. Dynamically assign Text and Grid styles based on mode
    let text_color = if is_dark_mode { &WHITE } else { &BLACK };
    let grid_color = if is_dark_mode { &DARK_GRID } else { &BLACK };
    let legend_bg = if is_dark_mode {
        DARK_BG.mix(0.8)
    } else {
        WHITE.mix(0.8)
    };

    let caption = format!("{} [{}]", plot_title, chart_type);

    let mut chart = ChartBuilder::on(root)
        .caption(caption, ("sans-serif", 40).into_font().color(text_color))
        .margin(20)
        .x_label_area_size(40)
        .y_label_area_size(50)
        .build_cartesian_2d(min_x..max_x, min_y..max_y)?;

    chart
        .configure_mesh()
        .x_desc(if matches!(chart_type, ChartType::Hist) {
            "Value"
        } else {
            "Sample"
        })
        .y_desc(if matches!(chart_type, ChartType::Hist) {
            "Count"
        } else {
            "Value"
        })
        .label_style(("sans-serif", 15).into_font().color(text_color))
        .axis_style(text_color)
        .bold_line_style(grid_color)
        .light_line_style(grid_color.mix(0.5))
        .draw()?;

    // 3. Setup Trace Colors (Swap dark blue for bright cyan in dark mode for visibility)
    let trace_colors: Vec<RGBColor> = if is_dark_mode {
        vec![CYAN, RED, GREEN, MAGENTA, YELLOW, WHITE]
    } else {
        vec![BLUE, RED, GREEN, MAGENTA, CYAN, BLACK]
    };

    for (i, name) in sensor_order.iter().enumerate() {
        if let Some(series_data) = plot_data.get(name) {
            let color = trace_colors[i % trace_colors.len()];

            match chart_type {
                ChartType::Line => {
                    chart
                        .draw_series(LineSeries::new(series_data.iter().copied(), color))?
                        .label(name)
                        .legend(move |(x, y)| PathElement::new(vec![(x, y), (x + 20, y)], color));
                }
                ChartType::Scatter => {
                    chart
                        .draw_series(PointSeries::of_element(
                            series_data.iter().copied(),
                            3,
                            color,
                            &|c, s, st| EmptyElement::at(c) + Circle::new((0, 0), s, st.filled()),
                        ))?
                        .label(name)
                        .legend(move |(x, y)| Circle::new((x + 10, y), 4, color.filled()));
                }
                ChartType::Bar | ChartType::Hist => {
                    chart
                        .draw_series(series_data.iter().map(|&(x, y)| {
                            Rectangle::new([(x - bar_half, 0.0), (x + bar_half, y)], color.filled())
                        }))?
                        .label(name)
                        .legend(move |(x, y)| {
                            Rectangle::new([(x, y - 5), (x + 20, y + 5)], color.filled())
                        });
                }
            }
        }
    }

    // Marks are points in time, which a histogram has no axis for
    if chart_type != ChartType::Hist {
        const ROW_HEIGHT: u32 = 17;
        let plot_height = chart.plotting_area().dim_in_pixel().1.max(ROW_HEIGHT);
        let row_step = (max_y - min_y) * f64::from(ROW_HEIGHT) / f64::from(plot_height);
        let mut rows = vec![Vec::new(); (plot_height / ROW_HEIGHT) as usize];

        for mark in marks.iter().filter(|m| m.x >= min_x && m.x <= max_x) {
            let line = PathElement::new(vec![(mark.x, min_y), (mark.x, max_y)], MARK_COLOR);
            chart.draw_series(std::iter::once(line))?;

            // Keep labels inside the plot and off each other
            let side = if mark.x > (min_x + max_x) / 2.0 {
                HPos::Right
            } else {
                HPos::Left
            };
            let style = ("sans-serif", 15)
                .into_font()
                .color(&MARK_COLOR)
                .pos(Pos::new(side, VPos::Top));
            let width = root.estimate_text_size(&mark.label, &style)?.0 as i32;
            let px = chart.backend_coord(&(mark.x, max_y)).0;
            let start = if matches!(side, HPos::Right) {
                px - width
            } else {
                px
            };

            // With every row taken, the line is drawn without its label
            if let Some(row) = free_row(&mut rows, start, start + width) {
                let y = max_y - row_step * row as f64;
                let text = Text::new(mark.label.clone(), (mark.x, y), style);
                chart.draw_series(std::iter::once(text))?;
            }
        }
    }

    // 4. Style the Legend
    chart
        .configure_series_labels()
        .label_font(("sans-serif", 20).into_font().color(text_color))
        .background_style(legend_bg)
        .border_style(text_color)
        .draw()?;

    root.present()?;
    Ok(())
}

fn build_histogram_data(
    data: &HashMap<String, Vec<(f64, f64)>>,
    sensor_order: &[String],
) -> HashMap<String, Vec<(f64, f64)>> {
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for series in data.values() {
        for &(_, y) in series {
            if y < ymin {
                ymin = y;
            }
            if y > ymax {
                ymax = y;
            }
        }
    }

    if !ymin.is_finite() || !ymax.is_finite() {
        return HashMap::new();
    }

    if (ymax - ymin).abs() < f64::EPSILON {
        ymin -= 1.0;
        ymax += 1.0;
    }

    let range = (ymax - ymin).max(f64::EPSILON);
    let bin_width = range / HIST_BINS as f64;

    let mut out = HashMap::new();

    for name in sensor_order {
        let Some(series) = data.get(name) else {
            continue;
        };

        if series.is_empty() {
            continue;
        }

        let mut counts = [0u32; HIST_BINS];
        for &(_, y) in series {
            let idx = ((y - ymin) / bin_width).floor() as isize;
            let idx = idx.clamp(0, (HIST_BINS as isize) - 1) as usize;
            counts[idx] += 1;
        }

        let points: Vec<(f64, f64)> = counts
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let center = ymin + (i as f64 + 0.5) * bin_width;
                (center, c as f64)
            })
            .collect();

        out.insert(name.clone(), points);
    }

    out
}

pub struct CsvStreamer {
    writer: BufWriter<std::fs::File>,
    headers: Vec<String>,
    header_written: bool,
    batching: bool,
}

impl CsvStreamer {
    pub fn new(filename: &str) -> std::io::Result<Self> {
        let path = Path::new(filename);
        let mut headers: Vec<String> = Vec::new();
        let mut header_written = false;

        if path.exists() {
            let meta = std::fs::metadata(path)?;
            if meta.len() > 0 {
                let existing = File::open(path)?;
                let mut reader = BufReader::new(existing);
                let mut first_line = String::new();
                if reader.read_line(&mut first_line)? > 0 {
                    let cols: Vec<String> = first_line
                        .trim_end_matches(['\r', '\n'])
                        .split(',')
                        .map(|s| s.to_string())
                        .collect();
                    // Our format is always: Timestamp,<sensor>,...
                    if cols.first().map(|s| s.as_str()) == Some("Timestamp") {
                        headers = cols.into_iter().skip(1).collect();
                    } else {
                        headers = cols;
                    }
                    header_written = true;
                }
            }
        }

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(filename)?;

        Ok(Self {
            writer: BufWriter::new(file),
            headers,
            header_written,
            batching: false,
        })
    }

    /// Hold back the per-row flush until `end_batch`
    pub fn begin_batch(&mut self) {
        self.batching = true;
    }

    pub fn end_batch(&mut self) -> std::io::Result<()> {
        self.batching = false;
        self.writer.flush()
    }

    pub fn write_row(&mut self, parsed_data: &[(String, f64)]) -> std::io::Result<()> {
        if parsed_data.is_empty() {
            return Ok(());
        }

        if !self.header_written {
            self.headers = parsed_data
                .iter()
                .map(|(name, _)| name.to_string())
                .collect();

            write!(self.writer, "Timestamp")?;
            for header in &self.headers {
                write!(self.writer, ",{}", header)?;
            }
            writeln!(self.writer)?;
            self.header_written = true;
        } else if self.headers.is_empty() {
            // Fallback if the existing file had no parseable header
            self.headers = parsed_data
                .iter()
                .map(|(name, _)| name.to_string())
                .collect();
        }

        write!(self.writer, "{}", get_timestamp())?;

        for header in &self.headers {
            if let Some((_, value)) = parsed_data.iter().find(|(name, _)| name == header) {
                write!(self.writer, ",{}", value)?;
            } else {
                write!(self.writer, ",")?;
            }
        }
        writeln!(self.writer)?;
        if !self.batching {
            self.writer.flush()?;
        }
        Ok(())
    }
}
