"""Validate image content on both sides of the network boundary."""

import io
import struct

from .errors import SuproWireError

MAX_IMAGE_BYTES = 5 * 1024 * 1024
FORMATS = {"image/png": "PNG", "image/jpeg": "JPEG", "image/webp": "WEBP"}


def check_image(raw: bytes, mime: str) -> None:
    from PIL import Image

    if not isinstance(mime, str) or mime not in FORMATS or not 0 < len(raw) <= MAX_IMAGE_BYTES:
        raise SuproWireError("invalid_arguments", "Invalid image type or size.")
    try:
        # Restrict decoder selection before parsing any untrusted file.
        formats = [FORMATS[mime]]
        with Image.open(io.BytesIO(raw), formats=formats) as image:
            if (
                image.format != formats[0]
                or max(image.size) > 8192
                or image.width * image.height > 16_000_000
                or getattr(image, "n_frames", 1) != 1
            ):
                raise SuproWireError(
                    "invalid_arguments", "Invalid image dimensions, format or frame count."
                )
            image.verify()
        with Image.open(io.BytesIO(raw), formats=formats) as image:
            image.load()
    except (
        OSError,
        ValueError,
        SyntaxError,
        EOFError,
        OverflowError,
        struct.error,
        Image.DecompressionBombError,
    ):
        raise SuproWireError("invalid_arguments", "Invalid image data.") from None
