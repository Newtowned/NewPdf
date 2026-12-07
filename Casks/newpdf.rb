cask "newpdf" do
  version "0.1.1"
  sha256 "9bc1d5e95a388971bf189e4814e4871226c82f253f530199daa4850fa34194f2"

  url "https://github.com/Newtowned/NewPdf/releases/download/v#{version}/NewPdf-#{version}-macos-arm64.zip"
  name "NewPdf"
  desc "Native macOS Sioyek-style PDF viewer built with Rust, GPUI, and PDFium"
  homepage "https://github.com/Newtowned/NewPdf"

  depends_on arch: :arm64
  depends_on macos: ">= :ventura"

  app "NewPdf.app"

  zap trash: [
    "~/.config/newpdf",
  ]

  caveats <<~EOS
    NewPdf is ad-hoc signed (not notarized by Apple).
    If macOS blocks the app on first launch, run:
      xattr -cr /Applications/NewPdf.app
  EOS
end
