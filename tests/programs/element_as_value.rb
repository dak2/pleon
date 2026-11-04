a = [1, 2, 3]
h = { "x" => 1 }
s = ["a", "b"]
puts a[1] + 1
puts 1 + a[2]
puts h["x"] * 2
puts s[0] + "!"
puts a[0] < a[1]
begin
  puts a[5] + 1
rescue NoMethodError => e
  puts e.message
end
begin
  puts 1 + a[-4]
rescue TypeError => e
  puts e.message
end
begin
  puts 1 < a[3]
rescue ArgumentError => e
  puts e.message
end
begin
  puts h["y"] - 1
rescue NoMethodError => e
  puts e.message
end
begin
  puts 2 * h["y"]
rescue TypeError => e
  puts e.message
end
begin
  puts s[2] + "!"
rescue NoMethodError => e
  puts e.message
end
puts 1.5 + a[0]
begin
  puts "x" + s[5]
rescue TypeError => e
  puts e.message
end
