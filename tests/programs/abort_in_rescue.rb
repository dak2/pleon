begin
  raise "boom"
rescue
  puts "rescued"
  abort
end
