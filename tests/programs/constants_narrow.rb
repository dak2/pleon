X = [1].first
Y = Array.new(0, 0).first
if X
  puts X + 1
end
unless Y.nil?
  puts Y + 1
end
puts "none" if Y.nil?
if X && X > 0
  puts X * 10
end
