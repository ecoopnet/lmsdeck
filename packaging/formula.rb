require "digest"
owner = ARGV.fetch(0)
abort "invalid owner" unless owner.match?(/\A[a-zA-Z0-9-]+\z/)
version = File.read("Cargo.toml")[/^version = "([^"]+)"/, 1]
base = "https://github.com/#{owner}/lmsdeck"
puts <<~FORMULA
  class Lmsdeck < Formula
    desc "Terminal model manager for LM Studio"
    homepage "#{base}"
    version "#{version}"
    license "MIT"
FORMULA
{"macos"=>"darwin", "linux"=>"linux"}.each do |platform,os|
  puts "\n  on_#{platform} do"
  %w[arm64 x64].each do |arch|
    file = "lmsdeck-#{version}-#{os}-#{arch}.tar.gz"
    puts "    on_#{arch == 'arm64' ? 'arm' : 'intel'} do"
    puts "      url \"#{base}/releases/download/v#{version}/#{file}\""
    puts "      sha256 \"#{Digest::SHA256.file("dist/release/#{file}").hexdigest}\""
    puts "    end"
  end
  puts "  end"
end
puts <<~'FORMULA'.lines.map { |l| l.strip.empty? ? l : "  #{l}" }

  def install
    bin.install "lmsdeck"
    doc.install "THIRD-PARTY-NOTICES.txt"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/lmsdeck --version")
    assert_path_exists doc/"THIRD-PARTY-NOTICES.txt"
  end
FORMULA
puts 'end'
