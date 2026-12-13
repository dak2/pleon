def am_bump(a, i)
  a[i] = a[i] + 1
  a[i]
end

[9, -9].each do |i|
  begin
    am_bump([1, 2, 3], i)
  rescue NoMethodError => e
    puts e.message
  end
end
am_bump([1, 2, 3], 9)
puts "unreachable"
