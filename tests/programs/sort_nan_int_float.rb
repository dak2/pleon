nan = 0.0 / 0.0
xs = [1, nan, 2.5, 7]
begin
  xs.sort
rescue ArgumentError => e
  puts e.class
end
begin
  xs.sort_by { |x| x }
rescue ArgumentError => e
  puts e.class
end
