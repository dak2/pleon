fps = 59.94
puts "fps: %.2f (in the last 10 frames)" % fps
pc = 0xc004
a = 0x5
puts "PC:%04X A:%02X X:%3d : %s" % [pc, a, -7, "nop"]
puts "%x %o %b %+d % d" % [-255, 8, 5, 3, 4]
puts "%-6s|%6.2s|" % ["ab", "xyz"]
puts "%e %g %08.3f" % [12345.678, 0.0001234, -1.23456]
puts "%s and %p" % [nil, "q"]
puts "%c%c" % [72, "i!"]
puts "%d%%" % 2**70
begin
  puts "%d %d" % [1]
rescue ArgumentError => e
  puts e.message
end
begin
  puts "%d" % "abc"
rescue ArgumentError => e
  puts e.message
end

puts "--profile-mode".tr("-", "_")
puts "hello".tr("a-y", "b-z")
puts "hello".tr("^l", "*")
puts "hello".tr("lo", "")
begin
  "a".tr("z-a", "x")
rescue ArgumentError => e
  puts e.message
end
puts "out-MODE-MODE.dump".sub("MODE", "cpu")
puts "a.b.c".sub(".", "\\0\\0")

path = "/tmp/pleon_text_methods_test.sav"
puts File.binwrite(path, "\x00\x01é")
bytes = File.binread(path)
p bytes.bytes
p bytes.bytesize
puts File.readable?(path)
File.delete(path)
puts File.readable?(path)
puts File.basename("/roms/Lan_Master.nes")
puts File.basename("dir/")
puts File.basename("/")
begin
  File.binread(path)
rescue SystemCallError => e
  puts e.message
end

stem = "Lan_" + "Master".tr("M", "m")
puts File.basename("/roms/" + stem + ".nes")

x = "a".tr("a", "A")
puts ("%d and then " + x) % ("9999999999999999999999" + x.length.to_s)
puts ("%x then " + x) % ("0x" + "ffffffffffffffffffff" + x.length.to_s)
begin
  puts "%2147483648d" % 1
rescue ArgumentError => e
  puts "#{e.class}: #{e.message}"
end
begin
  puts "%.2147483648d" % 1
rescue ArgumentError => e
  puts "#{e.class}: #{e.message}"
end
begin
  puts "%*d" % [2**31, 1]
rescue RangeError => e
  puts "#{e.class}: #{e.message}"
end
begin
  puts "%.*d" % [2**31, 1]
rescue RangeError => e
  puts "#{e.class}: #{e.message}"
end
puts "%.*d" % [-1, 1]
puts "hello".tr("el", "^x")
begin
  File.binwrite("/dev/full", "x")
rescue SystemCallError => e
  puts e.message
end
