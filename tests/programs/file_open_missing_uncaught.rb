puts "before"
File.open("/tmp/pleon_no_such_dir/missing.txt") do |f|
  puts f.gets
end
