# Build environment for Fundus; same Fedora version as the system, so the libraries match
ARG VERSION=45
FROM registry.fedoraproject.org/fedora:${VERSION}
RUN dnf install -y --setopt=install_weak_deps=False cargo clippy rustfmt gcc \
    gtk4-devel libadwaita-devel gtksourceview5-devel poppler-glib-devel gnome-desktop4-devel gnome-autoar-devel \
    && dnf clean all
