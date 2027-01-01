PREFIX ?= /usr/local
MANDIR ?= $(PREFIX)/share/man

.PHONY: install-man
install-man:
	install -d "$(DESTDIR)$(MANDIR)/man1" "$(DESTDIR)$(MANDIR)/zh_CN/man1"
	install -m 0644 man/zmd.1 "$(DESTDIR)$(MANDIR)/man1/zmd.1"
	install -m 0644 man/zh_CN/zmd.1 "$(DESTDIR)$(MANDIR)/zh_CN/man1/zmd.1"
