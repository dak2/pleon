path = "/tmp/pleon_file_io_test.txt"
words = ["alpha", "beta", "gamma"]
File.open(path, "w") do |f|
  i = 0
  while i < 3
    f.puts(words[i] + " " + i.to_s)
    i += 1
  end
  f.print("tail")
end

count = 0
File.open(path) do |f|
  f.each_line do |line|
    count += 1
    print line.strip + "|"
  end
end
puts ""
puts count

v = File.open(path, "r") { |f| f.gets }
puts v
n = File.open(path, "a") { |f| f.puts("more\n") }
puts n.nil?

f = File.new(path, "r")
puts f.gets.strip
puts f.gets.strip
f.close
f.close

first = nil
File.open(path) do |g|
  g.each_line do |line|
    first = line
    break
  end
end
puts first

File.open(path, "w") { |h| h.print("") }
File.open(path) { |h| puts h.gets.nil? }

begin
  File.open(path, "r") { |h| h.puts("x") }
rescue IOError => e
  puts e.message
end
begin
  File.open(path, "w") { |h| h.gets }
rescue IOError => e
  puts e.message
end
begin
  c = File.open(path, "w")
  c.close
  c.print("x")
rescue IOError => e
  puts e.message
end
begin
  File.open(path, "z")
rescue ArgumentError => e
  puts e.message
end
begin
  File.open("/tmp/pleon_no_such_dir/x.txt")
rescue Errno::ENOENT => e
  puts e.message
end
begin
  File.open("/tmp", "w")
rescue SystemCallError => e
  puts e.class
end

begin
  File.open(path, "w") do |h|
    h.puts("before raise")
    raise "boom"
  end
rescue RuntimeError => e
  puts e.message
end
File.open(path) { |h| puts h.gets }

puts File.delete(path)
begin
  File.delete(path)
rescue Errno::ENOENT => e
  puts e.message
end

File.open(path, "w") { |f| f.puts("aaa"); f.puts("bbb"); f.puts("ccc") }
File.open(path, "r+") do |f|
  puts f.gets
  f.puts("XXX")
end
File.open(path) { |f| f.each_line { |l| puts l } }
File.delete(path)
