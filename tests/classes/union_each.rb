class UnionEach
  def self.go(addr)
    (addr.is_a?(Integer) ? [addr] : addr).each do |a|
      print "#{a} "
    end
    puts ""
    p((addr.is_a?(Integer) ? [addr] : addr).map { |a| a * 2 })
  end
end
UnionEach.go(5)
UnionEach.go(1..4)
UnionEach.go(3...3)
