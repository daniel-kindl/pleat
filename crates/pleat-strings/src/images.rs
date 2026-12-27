//! Why an image cannot be shown.

texts! {
    TOO_LARGE = "too large";
    NO_PLACE = "no place to draw it";
    not_a_png(error) = "not a valid PNG file: {error}";
    NEITHER_PNG_NOR_SVG = "neither a PNG nor an SVG file";
    neither_png_nor_valid_svg(error) = "neither a PNG nor a valid SVG file: {error}";
    NOT_A_FILE = "not a file";
    NOT_A_PATH = "not a path in the folder";
    OUTSIDE_THE_FOLDER = "outside the folder";
    NOT_FOUND = "not found";
    NO_PERMISSION = "no permission";
    cannot_run_decoder(error) = "cannot run its decoder: {error}";
    NO_ANSWER = "its decoder gave no answer";
    TOO_LONG = "takes too long to draw";
    TOO_MUCH_MEMORY = "takes too much memory to draw";
    DECODER_FAILED = "its decoder failed";
}
