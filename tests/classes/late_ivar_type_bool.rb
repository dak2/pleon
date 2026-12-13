class LbSwitch
  def flip
    puts "start"
    @on = !@on
  end
end

LbSwitch.new.flip
