"""Package version for the Bathyal Python SDK."""

from importlib.metadata import PackageNotFoundError, version

try:
    __version__ = version("bathyal")
except PackageNotFoundError:
    __version__ = "0.0.0+unknown"
