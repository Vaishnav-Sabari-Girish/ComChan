# Used by COPR's SCM source type with build method "make srpm".
# COPR runs: make -f .copr/Makefile srpm outdir=<dir> spec=<path-to-spec>
.RECIPEPREFIX := >

spec   ?= comchan.spec
outdir ?= $(CURDIR)
DNF    ?= dnf

NAME         := comchan
VERSION      := 0.16.0 
UPSTREAM_DIR := ComChan-$(VERSION)
SRC_URL      := https://github.com/Vaishnav-Sabari-Girish/ComChan/archive/refs/tags/v$(VERSION).tar.gz

.PHONY: srpm
srpm:
> @echo "spec=$(spec) VERSION=$(VERSION) URL=$(SRC_URL)"
> $(DNF) -y install cargo rust rpm-build curl tar xz git gcc
> curl -fsSL -o $(NAME)-$(VERSION).tar.gz $(SRC_URL)
> tar -xzf $(NAME)-$(VERSION).tar.gz
> cd $(UPSTREAM_DIR) && cargo vendor vendor > /dev/null
> tar -cJf $(NAME)-$(VERSION)-vendor.tar.xz -C $(UPSTREAM_DIR) vendor
> rpmbuild -bs $(spec) --define "_sourcedir $(CURDIR)" --define "_srcrpmdir $(outdir)"
