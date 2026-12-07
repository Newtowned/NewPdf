cask "newpdf" do
  version "0.1.0"
  sha256 "3ab476cf797d449919ee51a21304ba0ae265df6ff709ecb3bdd58e44f4a06519"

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
