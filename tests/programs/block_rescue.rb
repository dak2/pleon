[1, 2, 0].each do |x|
  puts 10 / x
rescue ZeroDivisionError => e
  puts "div: #{e.message}"
end

tries = 0
[1].each do |x|
  tries += 1
  raise "t" if tries < 3
  puts "ok #{tries} #{x}"
rescue
  retry
end

l = -> do
  raise "in lambda"
rescue => e
  puts e.message
  1
ensure
  puts "lambda ensure"
end
puts l.call

[1, 2].each do |x|
  next if x == 1
  puts x
ensure
  puts "e#{x}"
end

r = [3, 4].map do |x|
  raise ArgumentError, "odd" if x.odd?
  x * 2
rescue ArgumentError
  0
end
puts r

def br_find
  [1, 2, 3].each do |x|
    return x * 10 if x == 2
  ensure
    puts "left #{x}"
  end
  0
end
puts br_find

3.times do |i|
  break if i == 1
  puts i
ensure
  puts "t#{i}"
end
