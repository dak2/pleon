puts "%x %X %o %b %B" % [255, 255, 255, 5, 5]
puts "%x %o %b" % [-1, -1, -1]
puts "%x %o %b" % [-16, -8, -2]
puts "%x %o %b" % [-255, -64, -5]
puts "%x %o %b %d" % [-256, -512, -1024, -7]
puts "%08x|%08o|%08b" % [-1, -1, -1]
puts "%8x|%-8x|%8o|%-8b|" % [-1, -1, -9, -3]
puts "%.8x|%.5o|%.6b" % [-1, -1, -1]
puts "%#x %#o %#b %#X %#B" % [-1, -1, -1, -1, -1]
puts "%#08x %#010b %#08o" % [-1, -5, -8]
puts "%#x %#o %#b %#X" % [255, 8, 5, 255]
puts "%#x %#o %#b %#d" % [0, 0, 0, 0]
puts "%+x %+o %+b % x % o % b" % [-255, -8, -5, 255, 8, 5]
puts "%+d %+d % d % d %+x" % [5, -5, 5, -5, 0]
puts "%05d|%-5d|%5d|%+05d|% 05d" % [-3, -3, -3, 3, 3]
puts "%.0d|%.0x|%.3d|%.5d|%.1d" % [0, 0, 5, -5, 12]
puts "%010.4d|%-10.4d|%10.4d|" % [42, 42, 42]
puts "%x %o %b %d" % [2**64, 2**64, 2**64, 2**64]
puts "%x %o %b %d" % [-2**64, -2**64, -2**64, -2**64]
puts "%x %o %b" % [-2**63, -2**63, -2**63]
puts "%x %o %b" % [2**62, -2**62 - 1, 2**62 - 1]
puts "%x %o %b %d" % [-2**100, -2**100 + 1, -2**65 - 3, -2**70]
puts "%020x|%-30o|%+040b" % [2**80, 2**80, 2**80]
puts "%#x %#o %#b" % [2**70, 2**70, 2**70]
puts "%030x|%.30x|%#.30o" % [-2**70, -2**70, -2**70]
puts "%d %i %u" % [4611686018427387903, 4611686018427387904, -4611686018427387905]
puts "%x %o" % [9223372036854775807, -9223372036854775807]
puts "%s|%5s|%-5s|%.2s|%5.1s|" % ["abc", "ab", "ab", "abc", "xyz"]
puts "%s|%5s|%.2s|%-6.3s|" % [:sym, :ab, :symbol, :abcdef]
puts "%s|%5s|%.1s|%3s|" % ["日本語", "日本", "日本語", "日"]
puts "%p|%7p|%.3p" % ["a", :b, "abcdef"]
puts "%c|%3c|%-3c|%c|%c" % [65, 66, 67, "日本", 0x65e5]
puts "%5.1f|%-8.3e|%+g|%08.2f" % [3.14159, 1234.5, 0.5, -2.5]
puts "%02x %5.1f %s" % [10, 2.5, "s"]
puts "%x" % 255
puts "%08.3f" % 1.5
puts "%.3s" % "abcdef"
puts "%*d|%-*d|%.*f" % [6, 42, 6, 42, 2, 1.5]
w = "5".to_i
puts "%0#{w}d|%-#{w}d|%#{w}x" % [1, 2, 255]

puts "hello world".tr("a-y", "b-z")
puts "hello world".tr("^aeiou", "*")
puts "hello world".tr("^aeiou", "")
puts "hello".tr("el", "ip")
puts "hello".tr("a-z", "A-Z")
puts "hello".tr("lo", "")
puts "hello".tr("l", "xyz")
puts "hello".tr("elo", "0-1")
puts "hello".tr("ll", "ab")
puts "hello".tr("a-el", "xyz")
puts "a-b-c".tr("-", "_")
puts "a-b-c".tr("a\\-c", "xyz")
puts "a^b".tr("^", "x")
puts "a^b".tr("a^", "xy")
puts "日本語 text".tr("日", "月")
puts "日本語 text".tr("^日", "?")
puts "日本語 text".tr("a-z", "A-Z")
puts "日本語".tr("^a", "x")
puts "日本語".tr("あ-ん", "ア-ン")
puts "ひらがな".tr("あ-ん", "ア-ン")
puts "abc".tr("a-c", "日本語")
puts "naïve café".tr("éï", "ei")
puts "naïve café".tr("a-z", "")
begin
  "a".tr("z-a", "x")
rescue ArgumentError => e
  puts e.message
end
s = "The quick brown fox jumps over the lazy dog. " * 20
puts s.tr("a-y", "b-z")[0, 50]
puts s.tr("a-y", "b-z")[-50, 50]
puts s.tr("^a-z", "_")[0, 50]
puts s.tr("aeiou", "")[0, 50]
puts s.tr("aeiou", "").length
puts s.tr("a-z", "A-Z").length
puts (s + "日本語").tr("a-z日", "A-Z月")[-60, 60]
puts (s + "日本語").tr("^a-z", "*")[-60, 60]
puts (s + "日本語").tr("a-z", "").length
puts s.tr("^o", "").length
puts s.tr("o", "0")[0, 50]
