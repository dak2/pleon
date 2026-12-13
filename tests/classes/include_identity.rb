class Never
  def ==(other)
    puts "=="
    false
  end
end

a = Never.new
b = Never.new
list = [a]
p list.include?(a)
p list.include?(b)
p list.count(a)
p list.count(b)
