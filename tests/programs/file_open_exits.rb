path = "/tmp/pleon_file_open_exits.txt"

File.open(path, "w") do |f|
  f.puts("after break")
  break
end
File.open(path) { |f| puts f.gets }

def write_and_return(path)
  File.open(path, "w") do |f|
    f.puts("after return")
    return 1
  end
  2
end
puts write_and_return(path)
File.open(path) { |f| puts f.gets }

File.open(path, "w") do |f|
  f.puts("after next")
  next
  f.puts("skipped")
end
File.open(path) { |f| f.each_line { |l| print l } }
puts File.delete(path)
