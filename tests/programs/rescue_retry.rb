attempts = 0
begin
  attempts += 1
  puts "attempt #{attempts}"
  raise ArgumentError, "flaky" if attempts < 3
  puts "succeeded"
rescue ArgumentError => e
  puts "retrying after #{e.message}"
  retry
end
puts attempts

tries = 0
begin
  tries += 1
  puts [1, 2].fetch(tries)
rescue IndexError
  retry if tries < 4
  puts "gave up at #{tries}"
end
