# Homebrew formula for Pagella (scaffold; publish a tap / release asset first).
#
# sha256 values are filled from the Release's SHA256SUMS after publishing;
# scripts/lint_packaging.sh only enforces the format and the asset naming.
class Pagella < Formula
  desc "CJK-first document engine in one binary: pdf/ofd/docx/epub read, typeset, write, rasterize"
  homepage "https://github.com/ntars/pagella"
  version "1.0.0"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/ntars/pagella/releases/download/1.0.0/pagella-1.0.0-aarch64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    else
      url "https://github.com/ntars/pagella/releases/download/1.0.0/pagella-1.0.0-x86_64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "https://github.com/ntars/pagella/releases/download/1.0.0/pagella-1.0.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    else
      url "https://github.com/ntars/pagella/releases/download/1.0.0/pagella-1.0.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  def install
    bin.install "pagella"
  end

  test do
    assert_match "pagella #{version}", shell_output("#{bin}/pagella --version")
  end
end
