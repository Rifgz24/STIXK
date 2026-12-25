use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf, process::ExitCode};
use stixk_core::{
    animated, convert, link,
    pack::Pack,
    telegram::{Client, Kind},
    video, wa,
};

type BoxErr = Box<dyn std::error::Error>;
type SyncErr = Box<dyn std::error::Error + Send + Sync>;

/// Jalankan `f` paralel di semua core, hasil tetap berurutan. Error pertama (urutan input) dikembalikan.
fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Result<R, SyncErr> + Sync) -> Result<Vec<R>, BoxErr> {
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).min(items.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<Result<R, SyncErr>>>> = items.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                *slots[i].lock().unwrap() = Some(f(item));
            });
        }
    });
    slots.into_iter().map(|m| m.into_inner().unwrap().expect("slot terisi").map_err(|e| e as BoxErr)).collect()
}

/// Satu stiker siap pakai: webp hasil konversi + PNG untuk tray icon.
struct Item {
    webp: Vec<u8>,
    tray: Vec<u8>,
}

#[derive(Parser)]
#[command(name = "stixk", about = "Konverter stiker Telegram <-> WhatsApp")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Ambil nama pack dari link Telegram.
    ParseLink { link: String },
    /// Ubah gambar statis (webp/png/jpg) jadi file .wastickers. Lebih dari 30 file dipecah jadi beberapa pack.
    WaPack {
        #[arg(long)]
        title: String,
        #[arg(long)]
        author: String,
        /// Prefix file output, misal `out/animals` menghasilkan `out/animals-1.wastickers`.
        #[arg(short, long)]
        output: PathBuf,
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Unduh pack Telegram dari link dan ubah jadi .wastickers (statis, .tgs, dan video .webm). Butuh TG_BOT_TOKEN.
    TgToWa {
        link: String,
        #[arg(long, default_value = "stixk")]
        author: String,
        /// Prefix file output. Default: nama pack di folder `out/`.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

/// Tulis satu atau beberapa .wastickers (maks 30 stiker per file). Mengembalikan jumlah file.
fn write_packs(title: &str, author: &str, output: &str, items: &[Item]) -> Result<usize, BoxErr> {
    let chunks: Vec<_> = items.chunks(wa::MAX_PER_PACK).collect();
    let total = chunks.len();
    for (i, chunk) in chunks.into_iter().enumerate() {
        let pack = Pack {
            title: if total > 1 { format!("{title} {}", i + 1) } else { title.to_string() },
            author: author.to_string(),
            tray_png: chunk[0].tray.clone(),
            stickers: chunk.iter().map(|it| it.webp.clone()).collect(),
        };
        let path = PathBuf::from(format!("{output}-{}.wastickers", i + 1));
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        fs::write(&path, pack.to_wastickers()?)?;
        println!("{} ({} stiker)", path.display(), chunk.len());
    }
    Ok(total)
}

fn static_item(src: &[u8]) -> Result<Item, BoxErr> {
    Ok(Item { webp: convert::static_to_wa(src)?, tray: convert::tray_png(src)? })
}

fn run(cli: Cli) -> Result<(), BoxErr> {
    match cli.cmd {
        Cmd::ParseLink { link } => println!("{}", link::parse_pack_name(&link)?),
        Cmd::WaPack { title, author, output, files } => {
            let items = files.iter().map(|f| static_item(&fs::read(f)?)).collect::<Result<Vec<_>, _>>()?;
            write_packs(&title, &author, &output.to_string_lossy(), &items)?;
        }
        Cmd::TgToWa { link, author, output } => {
            let name = link::parse_pack_name(&link)?;
            let client = Client::from_env()?;
            let set = client.get_sticker_set(&name)?;
            if !set.sticker_type.is_empty() && set.sticker_type != "regular" {
                return Err(format!("tipe pack '{}' belum didukung (hanya regular)", set.sticker_type).into());
            }
            let of = |k: Kind| set.stickers.iter().filter(move |s| s.kind() == k).collect::<Vec<_>>();
            let (statics, anims, videos) = (of(Kind::Static), of(Kind::Animated), of(Kind::Video));
            println!(
                "{} ({}): {} statis, {} animasi (.tgs), {} video (.webm)",
                set.title, set.name, statics.len(), anims.len(), videos.len()
            );
            // WA melarang campuran statis dan animasi dalam satu pack, jadi dipisah per jenis.
            // .tgs dan .webm sama-sama jadi animated WebP, jadi digabung di pack animasi.
            let out = output.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| format!("out/{}", set.name));
            let mut written = 0;
            if statics.len() >= wa::MIN_PER_PACK {
                let items = par_map(&statics, |s| -> Result<Item, SyncErr> {
                    let src = client.download(&s.file_id)?;
                    Ok(Item { webp: convert::static_to_wa(&src)?, tray: convert::tray_png(&src)? })
                })?;
                written += write_packs(&set.title, &author, &format!("{out}-static"), &items)?;
            } else if !statics.is_empty() {
                eprintln!("lewati {} stiker statis (WA butuh minimal {} per pack)", statics.len(), wa::MIN_PER_PACK);
            }
            let moving: Vec<_> = set.stickers.iter().filter(|s| s.kind() != Kind::Static).collect();
            if moving.len() >= wa::MIN_PER_PACK {
                let items = par_map(&moving, |s| -> Result<Item, SyncErr> {
                    let raw = client.download(&s.file_id)?;
                    let (webp, tray) = match s.kind() {
                        Kind::Animated => animated::tgs_to_wa(&raw)?,
                        Kind::Video => video::webm_to_wa(&raw)?,
                        Kind::Static => unreachable!(),
                    };
                    Ok(Item { webp, tray })
                })?;
                written += write_packs(&set.title, &author, &format!("{out}-animated"), &items)?;
            } else if !moving.is_empty() {
                eprintln!("lewati {} stiker animasi/video (WA butuh minimal {} per pack)", moving.len(), wa::MIN_PER_PACK);
            }
            if written == 0 {
                return Err("tidak ada stiker yang bisa dikonversi".into());
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
