Name:           pagella
Version:        1.0.0
Release:        1%{?dist}
Summary:        CJK-first document engine in one binary
License:        MIT
URL:            https://github.com/ntars/pagella
Source0:        pagella-%{version}-x86_64-unknown-linux-gnu.tar.gz

%description
Pagella reads, typesets, writes and rasterizes PDF/OFD/DOCX/EPUB and other
document formats, with native Chinese typesetting support.

%prep
%setup -q

%install
install -D -m 0755 pagella %{buildroot}%{_bindir}/pagella

%files
%{_bindir}/pagella

%changelog
