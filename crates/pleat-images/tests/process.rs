//! The decoder process: this program is both Pleat and its decoder.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use pleat_images::{DECODER, Picture, Space, TIME_LIMIT, load, run_decoder};

const PLACE: Space = Space {
    width: 100.,
    scale: 1.,
};

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().is_some_and(|first| first == DECODER) {
        return run_decoder(arguments);
    }
    let folder = std::env::temp_dir().join(format!("pleat-images-process-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_else(|error| panic!("{error}"));
    let program = std::env::current_exe().unwrap_or_else(|error| panic!("{error}"));
    let test = Test { folder, program };
    test.a_picture_comes_back();
    test.a_reason_comes_back();
    test.a_decoder_that_does_not_end_is_ended();
    #[cfg(target_os = "linux")]
    test.a_decoder_that_takes_too_much_memory_is_ended();
    test.a_decoder_that_fails_is_an_error();
    std::fs::remove_dir_all(&test.folder).ok();
    eprintln!("the decoder process: all checks passed");
    ExitCode::SUCCESS
}

struct Test {
    folder: PathBuf,
    program: PathBuf,
}

impl Test {
    fn load(&self, content: &str) -> Result<Picture, String> {
        let head = "<svg xmlns='http://www.w3.org/2000/svg' width='50' height='40'>";
        let file = format!("{head}{content}</svg>");
        self.load_in(PLACE, &file)
    }

    fn load_in(&self, space: Space, file: &str) -> Result<Picture, String> {
        let written = std::fs::write(self.folder.join("a.svg"), file);
        written.unwrap_or_else(|error| panic!("{error}"));
        load(&self.program, &self.folder, "a.svg", space)
    }

    fn a_picture_comes_back(&self) {
        let picture = self.load("<rect width='50' height='40' fill='#010203'/>");
        let picture = picture.unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(picture.frame.buffer().dimensions(), (50, 40));
        assert_eq!((picture.width, picture.height), (50., 40.));
        assert_eq!(picture.frame.buffer().as_raw()[..4], [3, 2, 1, 255]);
    }

    fn a_reason_comes_back(&self) {
        let error = self.load("<").err().unwrap_or_default();
        assert!(
            error.starts_with("neither a PNG nor a valid SVG file: "),
            "{error}"
        );
        let missing = load(&self.program, &self.folder, "none.svg", PLACE);
        assert_eq!(missing.err().as_deref(), Some("not found"));
    }

    /// A few masks, each used twice in the next one: the parser would need
    /// years.
    fn a_decoder_that_does_not_end_is_ended(&self) {
        let masks = (1..60).map(|index| {
            let before = index - 1;
            let part = format!("<rect width='9' height='9' mask='url(#m{before})'/>");
            format!("<mask id='m{index}'>{part}{part}</mask>")
        });
        let masks: String = masks.collect();
        let start = Instant::now();
        let error = self.load(&format!(
            "{masks}<rect width='9' height='9' mask='url(#m59)'/>"
        ));
        let limits = ["takes too long to draw", "takes too much memory to draw"];
        let error = error.err().unwrap_or_default();
        assert!(limits.contains(&error.as_str()), "{error}");
        assert!(start.elapsed() < TIME_LIMIT + Duration::from_secs(5));
    }

    /// Each part of a filter keeps a picture of its own, here of 31 MB.
    #[cfg(target_os = "linux")]
    fn a_decoder_that_takes_too_much_memory_is_ended(&self) {
        let size = "width='2800' height='2800'";
        let parts = (0..99).map(|part| format!("<feFlood result='r{part}'/>"));
        let parts: String = parts.collect();
        let file = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' {size}><filter id='f'>{parts}</filter><rect {size} filter='url(#f)'/></svg>"
        );
        let space = Space {
            width: 2800.,
            scale: 1.,
        };
        let error = self.load_in(space, &file).err();
        assert_eq!(error.as_deref(), Some("takes too much memory to draw"));
    }

    fn a_decoder_that_fails_is_an_error(&self) {
        std::fs::write(self.folder.join("b.svg"), "").unwrap_or_else(|error| panic!("{error}"));
        let none = Path::new("no such program");
        let error = load(none, &self.folder, "b.svg", PLACE)
            .err()
            .unwrap_or_default();
        assert!(error.starts_with("cannot run its decoder: "), "{error}");
    }
}
