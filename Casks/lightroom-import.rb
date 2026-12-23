cask "lightroom-import" do
  version "0.2.0"
  sha256 :no_check

  url "https://github.com/benbristow/lightroomimport/releases/download/v#{version}/LightroomImport-#{version}.dmg"
  name "Lightroom Import"
  desc "Copy JPG and RAW photos from SD cards into date-based folders"
  homepage "https://github.com/benbristow/lightroomimport"

  app "LightroomImport.app"

  zap trash: [
    "~/Library/Application Support/me.bristow.lightroomimport",
  ]

  caveats <<~EOS
    Lightroom Import is ad-hoc signed (not notarized with an Apple Developer ID).
    To install without macOS Gatekeeper blocking first launch, run:
      brew install --cask --no-quarantine lightroom-import

    Or, if already installed, clear the quarantine attribute manually:
      xattr -dr com.apple.quarantine /Applications/LightroomImport.app
  EOS
end
