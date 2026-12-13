# Used by COPR's SCM source type with build method "make srpm".
# COPR runs: make -f .copr/Makefile srpm outdir=<dir> spec=<clone dir>
# Note: COPR's `spec` variable is the clone directory, not the spec file,
# so we ignore it and use our own SPEC_FILE.
.RECIPEPREFIX := >

SPEC_FILE := $(CURDIR)/comchan.spec
outdir    ?= $(CURDIR)

NAME         := comchan
VERSION      := 0.16.0 
UPSTREAM_DIR := ComChan-$(VERSION)
SRC_URL      := https://github.com/Vaishnav-Sabari-Girish/ComChan/archive/refs/tags/v$(VERSION).tar.gz

.PHONY: srpm
srpm:
> @echo "CURDIR=$(CURDIR) SPEC_FILE=$(SPEC_FILE) outdir=$(outdir) VERSION=$(VERSION)"
> dnf -y install cargo rust rpm-build curl tar xz git gcc
> curl -fsSL -o $(NAME)-$(VERSION).tar.gz $(SRC_URL)
> tar -xzf $(NAME)-$(VERSION).tar.gz
> cd $(UPSTREAM_DIR) && cargo vendor vendor > /dev/null
> tar -cJf $(NAME)-$(VERSION)-vendor.tar.xz -C $(UPSTREAM_DIR) vendor
> rpmbuild -bs $(SPEC_FILE) --define "_sourcedir $(CURDIR)" --define "_srcrpmdir $(outdir)"
