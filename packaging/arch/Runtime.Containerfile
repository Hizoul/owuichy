FROM docker.io/library/archlinux@sha256:996c3a1d6b0d87b01242f6fcd8cfa3ad3eece1a67ab5c8f108e20af1d7b97bdd
# Only declared app runtime dependencies plus probe/validation utilities.
RUN pacman -Syu --noconfirm --needed gcc-libs glibc qt6-base qt6-declarative \
    qt6-wayland dbus sqlite hicolor-icon-theme desktop-file-utils
ENV QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software LANG=C.UTF-8
