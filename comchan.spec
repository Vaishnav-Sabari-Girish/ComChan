# comchan is a Rust binary crate. COPR builds run without network access by
# default, so all crates are vendored into Source1 by .copr/Makefile at SRPM
# creation time (where network is available).

# Cargo.toml sets strip = true, so there is nothing for debuginfo to extract.
%global debug_package %{nil}

Name:           comchan
Version:        0.16.0
Release:        1%{?dist}
Summary:        Blazingly fast and minimal serial monitor for embedded applications

# comchan itself is MIT. The binary statically links many crates; after the
# first successful build, take the combined expression from the output of
# %%cargo_license_summary (also saved in LICENSE.dependencies) and put it here,
# e.g. "MIT AND (Apache-2.0 OR MIT) AND ..."
License:        MIT
URL:            https://github.com/Vaishnav-Sabari-Girish/ComChan
Source0:        %{url}/archive/refs/tags/v%{version}.tar.gz#/%{name}-%{version}.tar.gz
# Created by .copr/Makefile (cargo vendor)
Source1:        %{name}-%{version}-vendor.tar.xz

ExclusiveArch:  %{rust_arches}

BuildRequires:  cargo-rpm-macros >= 24
BuildRequires:  gcc
BuildRequires:  pkgconfig
# serialport / probe-rs (libudev)
BuildRequires:  pkgconfig(libudev)
# btleplug (BLE feature)
BuildRequires:  pkgconfig(dbus-1)
# plotters "ttf" feature (font-kit)
BuildRequires:  pkgconfig(freetype2)
BuildRequires:  pkgconfig(fontconfig)

%description
ComChan (Communication Channel) is a fast, minimal serial monitor for embedded
systems and serial communication. It supports reading and writing serial data,
a terminal-based plotter (line, bar, scatter, histogram), 3D IMU telemetry,
dual-port side-by-side monitoring, BLE (Nordic UART Service) streaming,
RTT/defmt logging via debug probes, hex dumps, CSV/log recording and replay,
and Rhai scripting.

This build enables the "ble" and "rhai" features. The "ratty" (Ratty terminal
3D rendering) feature is not enabled.

%prep
%autosetup -n ComChan-%{version} -a1
%cargo_prep -v vendor

%build
export RUSTFLAGS="%{build_rustflags}"
%{__cargo} build %{__cargo_common_opts} --offline --release --features ble,rhai
%{cargo_license_summary}
%{cargo_license} > LICENSE.dependencies
%{cargo_vendor_manifest}

%install
install -Dpm 0755 target/release/%{name} %{buildroot}%{_bindir}/%{name}

%files
%license LICENSE
%license LICENSE.dependencies
%license cargo-vendor.txt
%doc README.md
%{_bindir}/%{name}

%changelog
* Sun Dec 13 2026 Your Name <you@example.com> - 0.16.0-1
- Initial COPR package
