class LbPick
  def pick
    puts "start"
    @b ? 1 : 2
  end
end

puts LbPick.new.pick
