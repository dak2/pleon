begin
  abort "bye"
rescue SystemExit => e
  puts e.status
  puts e.message
end
puts "out"
abort "really"
